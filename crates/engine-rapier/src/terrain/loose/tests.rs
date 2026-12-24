use super::*;
use engine_terrain::{Brush, CellCoord, EditMode, Material};

fn fixture(surface: TerrainSurface) -> (PhysicsWorld, TerrainFragment) {
    let terrain = Terrain::generate(
        13,
        13,
        0.5,
        vec![
            Material {
                id: MaterialId(1),
                hardness: 100,
            },
            Material {
                id: MaterialId(2),
                hardness: 180,
            },
        ],
        |c| {
            if c.y > 8 {
                MaterialId::VOID
            } else if c.x < 6 {
                MaterialId(1)
            } else {
                MaterialId(2)
            }
        },
    )
    .unwrap();
    let mut world = PhysicsWorld::new(Default::default());
    let fragment = TerrainFragment::insert(
        &mut world,
        PhysicsId::new(1),
        DetachedTerrain {
            terrain,
            parent_offset: Vec2::ZERO,
        },
        BodyMotion {
            position: Vec2::new(7.0, -3.0),
            angle: 0.6,
            linear_velocity: Vec2::new(2.0, 1.0),
            angular_velocity: 0.4,
        },
        Vec2::new(7.0, -3.0),
        TerrainSpec {
            surface,
            ..Default::default()
        },
    )
    .unwrap();
    (world, fragment)
}
fn body(f: &mut TerrainFragment) -> TerrainBodyMut<'_> {
    TerrainBodyMut {
        terrain: &mut f.terrain,
        geometry: &mut f.geometry,
        assembly: &mut f.assembly,
    }
}
fn edit(work: u8) -> TerrainEdit {
    TerrainEdit {
        brush: Brush::Circle {
            center: CellCoord::new(6, 8),
            radius: 2,
        },
        mode: EditMode::Damage(work),
    }
}

#[test]
fn damage_releases_only_broken_material_with_source_motion_and_matching_surfaces() {
    for surface in [
        TerrainSurface::Blocks,
        TerrainSurface::Contour,
        TerrainSurface::Interpolated,
    ] {
        let (mut world, mut source) = fixture(surface);
        let initial = source
            .terrain
            .cells()
            .iter()
            .filter(|c| c.material != MaterialId::VOID)
            .count();
        let motion = world.motion(source.assembly.body()).unwrap();
        let center = world.center_of_mass(source.assembly.body()).unwrap();
        let mut loose = LooseTerrain::new(Default::default()).unwrap();
        let mut next = 2;
        let plan = PreparedRelease::new(&source.terrain, &[edit(160)]).unwrap();
        assert!(plan.grain_count() > 0);
        let committed = loose
            .commit(&mut world, body(&mut source), plan, &mut next)
            .unwrap();
        assert!(committed.fragments.is_empty());
        for grain in loose.iter() {
            assert_eq!(grain.cell().material, MaterialId(1));
            let actual = world.motion(grain.body()).unwrap();
            let offset = actual.position - center;
            assert!(
                actual.linear_velocity.distance_to(
                    motion.linear_velocity
                        + Vec2::new(-offset.y, offset.x) * motion.angular_velocity
                ) < 0.00001
            );
        }
        assert!(
            source
                .terrain
                .cells()
                .iter()
                .any(|c| c.material == MaterialId(2) && c.durability == 20)
        );
        assert!(source.geometry.is_current(&source.terrain));
        let plan = PreparedRelease::new(&source.terrain, &[edit(20)]).unwrap();
        loose
            .commit(&mut world, body(&mut source), plan, &mut next)
            .unwrap();
        assert!(
            loose
                .iter()
                .any(|g| g.cell().material == MaterialId(2) && g.cell().durability == 20)
        );
        assert_eq!(
            initial,
            source
                .terrain
                .cells()
                .iter()
                .filter(|c| c.material != MaterialId::VOID)
                .count()
                + loose.len()
        );
        loose.audit(&world).unwrap();
    }
}

#[test]
fn capacity_stale_plans_and_duplicate_identities_cannot_publish_half_an_edit() {
    let (mut world, mut source) = fixture(TerrainSurface::Blocks);
    let initial = source.terrain.clone();
    let motion = world.motion(source.assembly.body());
    let mut loose = LooseTerrain::new(LooseTerrainConfig {
        max_grains: 1,
        ..Default::default()
    })
    .unwrap();
    let mut next = 2;
    let plan = PreparedRelease::new(&source.terrain, &[edit(160)]).unwrap();
    assert_eq!(
        loose
            .commit(&mut world, body(&mut source), plan, &mut next)
            .unwrap_err(),
        ReleaseError::Capacity
    );
    assert_eq!(source.terrain, initial);
    assert_eq!(world.motion(source.assembly.body()), motion);
    assert_eq!(world.body_count(), 1);
    assert_eq!(next, 2);
    assert!(loose.is_empty());
    let mut loose = LooseTerrain::new(Default::default()).unwrap();
    let plan = PreparedRelease::new(&source.terrain, &[edit(160)]).unwrap();
    let mut duplicate = 1;
    assert!(
        loose
            .commit(&mut world, body(&mut source), plan.clone(), &mut duplicate)
            .is_err()
    );
    assert_eq!(source.terrain, initial);
    source.terrain.apply(edit(1)).unwrap();
    source.geometry.refresh(&source.terrain);
    let damaged = source.terrain.clone();
    assert!(
        loose
            .commit(&mut world, body(&mut source), plan, &mut next)
            .is_err()
    );
    assert_eq!(source.terrain, damaged);
    assert_eq!(world.body_count(), 1);
}

#[test]
fn a_launched_cell_keeps_its_material_and_motion_and_fails_atomically() {
    use engine_terrain::Cell;

    let (mut world, source) = fixture(TerrainSurface::Blocks);
    let mut pool = LooseTerrain::new(LooseTerrainConfig {
        max_grains: 1,
        shape: GrainShape::Hexagon,
        ..Default::default()
    })
    .unwrap();
    let motion = BodyMotion {
        position: Vec2::new(0., 3.),
        angle: 0.4,
        linear_velocity: Vec2::new(-7., 12.),
        angular_velocity: 0.5,
    };
    let id = PhysicsId::new(2);
    let cell = Cell {
        material: MaterialId(1),
        durability: 83,
    };
    let bodies = world.body_count();
    for (key, grain) in [(id, Cell::VOID), (source.id, cell)] {
        assert!(matches!(
            pool.launch_cell(&mut world, key, grain, 0.5, motion),
            Err(ReleaseError::Invalid(_))
        ));
        assert!(pool.is_empty());
        assert_eq!(world.body_count(), bodies);
    }

    let body = pool.launch_cell(&mut world, id, cell, 0.5, motion).unwrap();
    let g = pool.iter().next().unwrap();
    assert_eq!(g.cell(), cell);
    assert_eq!(g.body(), body);
    assert_eq!(world.body_mass(body), Some(0.25));
    let actual = world.motion(body).unwrap();
    assert_eq!(actual.position, motion.position);
    assert!((actual.angle - motion.angle).abs() < 1e-5);
    assert_eq!(actual.angular_velocity, motion.angular_velocity);
    assert_eq!(actual.linear_velocity, motion.linear_velocity);
    assert_eq!(
        pool.launch_cell(&mut world, PhysicsId::new(3), cell, 0.5, motion),
        Err(ReleaseError::Capacity)
    );
    assert_eq!(pool.len(), 1);
    assert_eq!(world.body_count(), bodies + 1);
    assert!(!world.contains_entity(PhysicsId::new(3)));
    pool.audit(&world).unwrap();
}

#[test]
fn partition_transfers_a_spinning_field_and_a_fracture_adds_no_kick() {
    use crate::world::{Flexure, JointId, JointRole};
    use engine_material::{Beam, ROCK};
    let (mut world, mut source) = fixture(TerrainSurface::Blocks);
    let a = source.assembly.body();
    let origin = world.center_of_mass(a).unwrap();
    let quantities = |w: &PhysicsWorld, id| {
        let mass = w.body_mass(id).unwrap();
        let m = w.motion(id).unwrap();
        let offset = w.center_of_mass(id).unwrap() - origin;
        let p = m.linear_velocity * mass;
        let spin = w.dynamic_body_inertia(id).unwrap() * m.angular_velocity;
        [mass, p.x, p.y, spin + offset.x * p.y - offset.y * p.x]
    };
    let total = quantities(&world, a);
    let right = (0..9)
        .flat_map(|y| (6..13).map(move |x| CellCoord::new(x, y)))
        .collect();
    let plan = PreparedRelease::partition(&source.terrain, [right]).unwrap();
    assert_eq!(plan.fragment_count(), 1);
    assert_eq!((plan.grain_count(), plan.discarded_cells()), (0, 0));
    let mut loose = LooseTerrain::new(Default::default()).unwrap();
    let mut next = 2;
    let split = loose
        .commit(&mut world, body(&mut source), plan, &mut next)
        .unwrap();
    let b = split.fragments[0].assembly.body();
    let left = quantities(&world, a);
    let right = quantities(&world, b);
    for i in 0..4 {
        assert!(
            (left[i] + right[i] - total[i]).abs() < 0.001,
            "{left:?} + {right:?} vs {total:?}"
        );
    }
    let joint = JointId::new(b.entity, JointRole::new(1));
    let join = |w: &mut PhysicsWorld| {
        Flexure::insert(
            w,
            joint,
            [a, b],
            origin,
            Vec2::X,
            ROCK,
            Beam::new(0.4, 2., 3.),
        )
        .unwrap()
    };
    let mut link = join(&mut world);
    assert!(link.sample(&world).unwrap().turn.abs() < 1e-6);
    let m = world.motion(b).unwrap();
    world.set_pose(b, m.position, m.angle + 0.1, true);
    let before = [a, b].map(|id| world.motion(id));
    let s = link.sample(&world).unwrap();
    assert!((s.turn - 0.1).abs() < 1e-6);
    let energy = 0.5 * s.stiffness * s.turn * s.turn;
    let first = link.soften(&mut world, 0.5).unwrap();
    assert_eq!(link.soften(&mut world, 0.5), Some(0.));
    assert_eq!(link.soften(&mut world, 0.75), None);
    assert_eq!(link.soften(&mut world, f32::NAN), None);
    assert_eq!(link.sample(&world).unwrap().turn, s.turn);
    let mut stale = link.clone();
    let last = link.soften(&mut world, 0.).unwrap();
    assert!((first + last - energy).abs() < 1e-5 * energy);
    assert_eq!(world.joint_count(), 0);
    assert_eq!(before, [a, b].map(|id| world.motion(id)));
    let mut replacement = join(&mut world);
    replacement.soften(&mut world, 0.5).unwrap();
    assert_eq!(stale.soften(&mut world, 0.), None);
    assert_eq!(world.joint_count(), 1);
}

#[test]
fn a_second_crop_preserves_each_cell_and_its_original_position() {
    let (_, source) = fixture(TerrainSurface::Interpolated);
    let region: Vec<_> = (4..9)
        .flat_map(|y| (3..11).map(move |x| CellCoord::new(x, y)))
        .collect();
    let plan = PreparedRelease::partition(&source.terrain, [region.clone()])
        .unwrap()
        .split_detached(|at| (at.y / 2, at.x / 4))
        .unwrap();
    assert_eq!(plan.fragment_count(), 9);
    assert_eq!(plan.changed_cells(), region.len() as u64);
    let mut seen = std::collections::BTreeSet::new();
    for part in plan.detached {
        let mut key = None;
        for (i, &cell) in part.terrain.cells().iter().enumerate() {
            if cell.material == MaterialId::VOID {
                continue;
            }
            let w = part.terrain.width() as usize;
            let at = CellCoord::new((i % w) as i32, (i / w) as i32);
            let point = part.parent_offset + part.terrain.cell_center(at);
            let orig = source.terrain.local_to_cell(point).unwrap();
            assert_eq!(source.terrain.cell_center(orig), point);
            assert_eq!(source.terrain.cell(orig), Some(cell));
            assert!(region.contains(&orig) && seen.insert((orig.x, orig.y)));
            let group = (orig.y / 2, orig.x / 4);
            assert_eq!(key.get_or_insert(group), &group);
        }
    }
    assert_eq!(seen.len(), region.len());
}

#[test]
fn partial_abrasion_stays_with_the_clod_and_breakthrough_retires_it_once() {
    let (mut world, mut source) = fixture(TerrainSurface::Blocks);
    let mut pool = LooseTerrain::new(Default::default()).unwrap();
    let cell = source.terrain.cell(CellCoord::new(1, 2)).unwrap();
    let id = PhysicsId::new(2);
    let body_id = pool
        .launch_cell(
            &mut world,
            id,
            cell,
            0.5,
            BodyMotion {
                position: Vec2::new(12., 5.),
                linear_velocity: Vec2::ZERO,
                angle: 0.,
                angular_velocity: 0.,
            },
        )
        .unwrap();
    pool.settle(&mut world, [body(&mut source)], 1. / 60.)
        .unwrap();
    assert_eq!(pool.settling_diagnostics().unsupported, 1);
    let mut invalid = world.clone();
    assert!(invalid.remove_entity(PhysicsId::new(1)));
    assert!(
        pool.settle(&mut invalid, [body(&mut source)], 1. / 60.)
            .is_err()
    );
    assert_eq!(pool.settling_diagnostics().unsupported, 1);
    let pose = world.motion(body_id);
    assert!(pool.abrade_grain(&mut world, id, cell, 95));
    assert_eq!(pose, world.motion(body_id));
    let scored = pool.iter().next().unwrap().cell();
    assert_eq!(scored.durability, 5);
    assert!(!pool.abrade_grain(&mut world, id, cell, 5));
    assert!(!pool.abrade_grain(&mut world, id, scored, 6));
    assert!(pool.abrade_grain(&mut world, id, scored, 5));
    assert!(!pool.abrade_grain(&mut world, id, scored, 5));
    assert!(!world.contains_entity(id));
    assert_eq!(pool.settling_diagnostics(), SettlingDiagnostics::default());
    assert!(pool.is_empty());
    assert_eq!(pool.deposited_cells(), 0);
    pool.audit(&world).unwrap();
}
