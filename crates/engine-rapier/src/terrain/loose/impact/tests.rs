use super::*;
use crate::world::{ColliderId, ColliderRole, ColliderSpec, PhysicsWorldConfig};
use engine_terrain::{CellCoord, EditMode, Material, TerrainEdit};

const DT: f32 = 1.0 / 60.0;
fn view(f: &mut TerrainFragment) -> TerrainBodyMut<'_> {
    TerrainBodyMut {
        terrain: &mut f.terrain,
        geometry: &mut f.geometry,
        assembly: &mut f.assembly,
    }
}
fn fixture(
    height: f32,
    angle: f32,
    config: LooseTerrainConfig,
) -> (PhysicsWorld, TerrainFragment, LooseTerrain) {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::new(0.0, -18.0).rotate_radians(angle),
        max_ccd_substeps: 4,
        ..Default::default()
    });
    let floor = PhysicsId::new(1);
    assert!(world.insert_body(
        BodyId::new(floor, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(0.0, -1.0).rotate_radians(angle),
            angle,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(floor, ColliderRole::PRIMARY, 0),
            20.0,
            1.0
        )]
    ));
    let mut terrain = Terrain::generate(
        12,
        8,
        1.0,
        vec![Material {
            id: MaterialId(1),
            hardness: 100,
        }],
        |c| {
            if (2..10).contains(&c.x) && (2..6).contains(&c.y) {
                MaterialId(1)
            } else {
                MaterialId::VOID
            }
        },
    )
    .unwrap();
    terrain
        .apply(TerrainEdit {
            brush: Brush::Capsule {
                start: CellCoord::new(2, 2),
                end: CellCoord::new(9, 2),
                radius: 0,
            },
            mode: EditMode::Damage(27),
        })
        .unwrap();
    let position = Vec2::new(0.0, 2.0 + height).rotate_radians(angle);
    let field = TerrainFragment::insert(
        &mut world,
        PhysicsId::new(2),
        DetachedTerrain {
            terrain,
            parent_offset: Vec2::ZERO,
        },
        BodyMotion {
            position,
            angle,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
        },
        position,
        TerrainSpec::default(),
    )
    .unwrap();
    (world, field, LooseTerrain::new(config).unwrap())
}
fn config() -> LooseTerrainConfig {
    LooseTerrainConfig {
        impact_fracture: Some(ImpactFractureConfig::default()),
        ..Default::default()
    }
}
fn solve(world: &mut PhysicsWorld, field: &TerrainFragment, pool: &mut LooseTerrain) {
    pool.capture_impact_motion(world, [(field.assembly.body(), &field.terrain)], DT);
    world.step(DT);
    pool.sample_impact_contacts(world);
}
fn quantity(terrain: &Terrain) -> (usize, u64) {
    terrain
        .cells()
        .iter()
        .filter(|c| c.material != MaterialId::VOID)
        .fold((0, 0), |(n, d), c| (n + 1, d + u64::from(c.durability)))
}

#[test]
fn a_priced_patch_obeys_the_contact_and_cell_budget_before_commit() {
    let (_, field, _) = fixture(2.0, 0.0, config());
    let source = &field.terrain;
    let before = source.hash();
    let target = CellCoord::new(5, 5);
    let contact = ContactPoint {
        position: source.cell_center(target) + Vec2::Y * 0.5,
        normal: Vec2::Y,
    };
    let limit = ImpactFractureConfig {
        max_cells: 1,
        ..Default::default()
    };
    let patch = PreparedRelease::impact_patch(source, contact, 20.0, limit).unwrap();
    assert_eq!(patch.grain_count(), 1);
    assert_eq!(patch.discarded_cells(), 0);
    assert_eq!(
        patch.terrain.cell(target).unwrap().material,
        MaterialId::VOID
    );
    assert_eq!(source.hash(), before);
    assert!(PreparedRelease::impact_patch(source, contact, limit.yield_speed, limit).is_err());
    let invalid = ContactPoint {
        normal: Vec2::ZERO,
        ..contact
    };
    assert!(PreparedRelease::impact_patch(source, invalid, 20.0, limit).is_err());
}

#[test]
fn hard_landings_chip_locally_preserve_damage_and_inherit_solved_motion() {
    for shape in [GrainShape::Round, GrainShape::Hexagon] {
        for angle in [0.0, 0.7] {
            let (mut world, mut field, mut pool) =
                fixture(12.0, angle, LooseTerrainConfig { shape, ..config() });
            let initial = quantity(&field.terrain);
            let mut next = 100;
            for _ in 0..180 {
                solve(&mut world, &field, &mut pool);
                if pool.impact_diagnostics().pending > 0 {
                    break;
                }
            }
            assert!(
                pool.impact_diagnostics().pending > 0,
                "{:?}",
                pool.impact_diagnostics()
            );
            let hit = *pool.impact.pending.values().next().unwrap();
            assert!(hit.contact.position.y < -1.9);
            let before = world.motion(field.assembly.body()).unwrap();
            let center = world.center_of_mass(field.assembly.body()).unwrap();
            let commit = pool
                .fracture_impacts(&mut world, [view(&mut field)], &mut next, 64)
                .unwrap()
                .unwrap();
            let mut after = quantity(&field.terrain);
            for fragment in &commit.release.fragments {
                let q = quantity(&fragment.terrain);
                after.0 += q.0;
                after.1 += q.1;
            }
            for g in pool.iter() {
                after.0 += 1;
                after.1 += u64::from(g.cell().durability);
                let m = world.motion(g.body()).unwrap();
                let offset = world.center_of_mass(g.body()).unwrap() - center;
                let expected = before.linear_velocity
                    + Vec2::new(-offset.y, offset.x) * before.angular_velocity;
                assert!(
                    m.linear_velocity.distance_to(expected) < 1e-4,
                    "no added kick"
                );
                let local = (m.position - before.position).rotate_radians(-before.angle);
                assert!(
                    local.distance_to(hit.contact.position) < 4.6,
                    "bounded patch at the contact: {local:?}"
                );
            }
            assert_eq!(after, initial);
            assert!((1..=16).contains(&pool.len()));
            assert!(quantity(&field.terrain).0 > 0, "retain a clump");
            assert_eq!(pool.impact_diagnostics().failures, 1);
            pool.audit(&world).unwrap();
        }
    }
}

#[test]
fn soft_landings_strong_material_and_sustained_support_do_not_erode() {
    for (height, strength) in [(0.3, 6.0), (12.0, 24.0), (-0.02, 6.0)] {
        let (mut world, mut field, mut pool) = fixture(
            height,
            0.0,
            LooseTerrainConfig {
                impact_fracture: Some(ImpactFractureConfig {
                    yield_speed: strength,
                    ..Default::default()
                }),
                ..config()
            },
        );
        let initial = field.terrain.clone();
        let mut next = 100;
        for _ in 0..600 {
            solve(&mut world, &field, &mut pool);
            assert!(
                pool.fracture_impacts(&mut world, [view(&mut field)], &mut next, 64)
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(field.terrain, initial);
        assert_eq!(next, 100);
        assert!(pool.impact_diagnostics().held_checks > 0);
    }
}

#[test]
fn queued_impacts_clone_replay_and_stale_edits_are_discarded() {
    let (mut world, mut field, mut pool) = fixture(12.0, 0.0, config());
    for _ in 0..180 {
        solve(&mut world, &field, &mut pool);
        if !pool.impact.pending.is_empty() {
            break;
        }
    }
    assert!(!pool.impact.pending.is_empty());
    let (mut clone_world, mut clone_field, mut clone_pool) =
        (world.clone(), field.clone(), pool.clone());
    let (mut next, mut clone_next) = (100, 100);
    let a = pool
        .fracture_impacts(&mut world, [view(&mut field)], &mut next, 64)
        .unwrap()
        .unwrap();
    let b = clone_pool
        .fracture_impacts(
            &mut clone_world,
            [view(&mut clone_field)],
            &mut clone_next,
            64,
        )
        .unwrap()
        .unwrap();
    assert_eq!(a.release.new_grains, b.release.new_grains);
    assert_eq!(field.terrain, clone_field.terrain);
    assert_eq!(pool.settling_hash(), clone_pool.settling_hash());
    assert_eq!(world.snapshot_bytes(), clone_world.snapshot_bytes());
    assert_eq!(next, clone_next);
    // An intervening blast/mining edit must not fracture changed geometry from
    // an old local contact point, even if the source identity still exists.
    let (mut world, mut field, mut pool) = fixture(12.0, 0.0, config());
    for _ in 0..180 {
        solve(&mut world, &field, &mut pool);
        if !pool.impact.pending.is_empty() {
            break;
        }
    }
    field
        .terrain
        .apply(TerrainEdit {
            brush: Brush::Circle {
                center: CellCoord::new(2, 2),
                radius: 0,
            },
            mode: EditMode::Damage(1),
        })
        .unwrap();
    let edited = field.terrain.clone();
    assert!(
        pool.fracture_impacts(&mut world, [view(&mut field)], &mut next, 64)
            .unwrap()
            .is_none()
    );
    assert_eq!(field.terrain, edited);
    assert_eq!(pool.impact_diagnostics().stale_hits, 1);
}

#[test]
fn refused_hits_are_atomic_and_never_retried_after_capacity_returns() {
    for grain_limit in [1, 192] {
        let (mut world, mut field, mut pool) = fixture(
            0.0,
            0.0,
            LooseTerrainConfig {
                max_grains: grain_limit,
                ..config()
            },
        );
        // A central, deep strike splits this clump. Both budgets must admit
        // the entire transfer before any field, ID, body or velocity changes.
        let body = field.assembly.body();
        pool.impact.pending.insert(
            body,
            Hit {
                revision: field.terrain.revision(),
                contact: ContactPoint {
                    position: Vec2::new(0.0, -2.0),
                    normal: -Vec2::Y,
                },
                impulse: 640.0,
                strongest: 640.0,
                speed: 20.0,
                mass: 32.0,
            },
        );
        let before = field.terrain.clone();
        let physics = world.snapshot_bytes();
        let mut next = 100;
        assert!(
            pool.fracture_impacts(&mut world, [view(&mut field)], &mut next, 0)
                .unwrap()
                .is_none()
        );
        assert_eq!(field.terrain, before);
        assert_eq!(world.snapshot_bytes(), physics);
        assert_eq!(next, 100);
        let d = pool.impact_diagnostics();
        if grain_limit == 1 {
            assert_eq!(d.capacity_denials, 1);
        } else {
            assert_eq!(d.fragment_denials, 1);
        }
        pool.config.max_grains = 192;
        assert!(
            pool.fracture_impacts(&mut world, [view(&mut field)], &mut next, 64)
                .unwrap()
                .is_none()
        );
        for _ in 0..120 {
            solve(&mut world, &field, &mut pool);
            assert!(
                pool.fracture_impacts(&mut world, [view(&mut field)], &mut next, 64)
                    .unwrap()
                    .is_none()
            );
        }
    }
}

#[test]
fn translating_support_uses_prescribed_velocity_and_contact_work_is_bounded() {
    let (mut world, field, mut pool) = fixture(
        0.0,
        0.0,
        LooseTerrainConfig {
            impact_fracture: Some(ImpactFractureConfig {
                max_contacts: 1,
                ..Default::default()
            }),
            ..config()
        },
    );
    let floor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
    world.set_body_kind(floor, BodyKind::KinematicPosition, true);
    world.set_velocity(field.assembly.body(), Vec2::new(0.0, -20.0), 0.0, true);
    for i in 1..=10 {
        // The clump and support descend together. Absolute speed is above the
        // yield threshold; their relative contact speed is close to zero.
        world.set_next_kinematic_pose(floor, Vec2::new(0.0, -1.0 - i as f32 * 20.0 * DT), 0.0);
        pool.capture_impact_motion(&world, [(field.assembly.body(), &field.terrain)], DT);
        world.step(DT);
        assert!(pool.strongest_landing(&world, floor, 2.).is_none());
        pool.sample_impact_contacts(&world);
        assert_eq!(pool.impact_diagnostics().pending, 0);
        assert!(pool.impact_diagnostics().scanned <= 1);
    }
    // A prescribed stationary endpoint overrides the previous solved velocity.
    let position = world.motion(floor).unwrap().position;
    world.set_next_kinematic_pose(floor, position, 0.0);
    assert_eq!(
        world.incoming_motion(floor, DT).unwrap().linear_velocity,
        Vec2::ZERO
    );
    world.set_next_kinematic_pose(floor, position, 0.1);
    assert!((world.incoming_motion(floor, DT).unwrap().angular_velocity - 6.0).abs() < 1e-4);
}

#[test]
fn between_solve_and_fracture_only_a_score_on_the_same_surface_keeps_the_hit() {
    for (prior_edit, damage, kept) in [(false, 5, true), (false, 100, false), (true, 5, false)] {
        let (mut world, mut field, mut pool) = fixture(12., 0., config());
        for _ in 0..180 {
            solve(&mut world, &field, &mut pool);
            if !pool.impact.pending.is_empty() {
                break;
            }
        }
        assert_eq!(pool.impact.pending.len(), 1);
        let mut next = 100;
        let edit = |amount| TerrainEdit {
            brush: Brush::Circle {
                center: CellCoord::new(2, 2),
                radius: 0,
            },
            mode: EditMode::Damage(amount),
        };
        if prior_edit {
            let plan = PreparedRelease::new(&field.terrain, &[edit(1)]).unwrap();
            pool.commit(&mut world, view(&mut field), plan, &mut next)
                .unwrap();
        }
        let plan =
            PreparedRelease::from_edits(&field.terrain, [MaterialEdit::Discard(edit(damage))])
                .unwrap();
        pool.commit_abrasion(&mut world, view(&mut field), plan, &mut next)
            .unwrap();
        let hit = pool
            .fracture_impacts(&mut world, [view(&mut field)], &mut next, 64)
            .unwrap();
        assert_eq!(hit.is_some(), kept);
        assert_eq!(pool.impact_diagnostics().stale_hits, u64::from(!kept));
        assert!(pool.impact.pending.is_empty());
    }
}

#[test]
fn landing_spends_only_lost_motion_and_expires_with_the_capture() {
    for angle in [0., 0.8] {
        let (mut world, field, mut pool) = fixture(12., angle, config());
        let floor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let body = field.assembly.body();
        let mut paid = false;
        for _ in 0..180 {
            pool.capture_impact_motion(&world, [(body, &field.terrain)], DT);
            let before = world.motion(body).unwrap();
            world.step(DT);
            if let Some(l) = pool.strongest_landing(&world, floor, 2.) {
                let after = world.motion(body).unwrap();
                let energy = |m: BodyMotion| {
                    0.5 * (l.mass * m.linear_velocity.dot(m.linear_velocity)
                        + world.dynamic_body_inertia(body).unwrap() * m.angular_velocity.powi(2))
                };
                assert_eq!(l.body, body);
                assert!(l.approach > 15. && l.rebound < l.approach);
                assert!(l.loss > 0. && l.loss <= energy(before) - energy(after) + 0.01);
                assert!(l.loss <= l.impulse * (l.approach - l.rebound) * 0.5 + 0.01);
                assert!(l.ground.normal.y > 0.99);
                assert!(pool.strongest_landing(&world, body, 2.).is_none());
                paid = true;
            }
            pool.sample_impact_contacts(&world);
            assert!(pool.strongest_landing(&world, floor, 2.).is_none());
            if paid {
                break;
            }
        }
        assert!(paid);
    }
}

fn meeting(drift: Vec2, speed: f32, skip: bool) -> Option<RockCollision> {
    let (mut world, a, mut pool) = fixture(40., 0., config());
    let pos = Vec2::new(8.125, 42.);
    let b = TerrainFragment::insert(
        &mut world,
        PhysicsId::new(3),
        DetachedTerrain {
            terrain: a.terrain.clone(),
            parent_offset: Vec2::ZERO,
        },
        BodyMotion {
            position: pos,
            angle: 0.,
            linear_velocity: drift - Vec2::X * speed,
            angular_velocity: 0.,
        },
        pos,
        TerrainSpec::default(),
    )
    .unwrap();
    let id = a.assembly.body();
    world.set_velocity(id, drift + Vec2::X * speed, 0., true);
    for _ in 0..12 {
        pool.capture_impact_motion(
            &world,
            [(id, &a.terrain), (b.assembly.body(), &b.terrain)],
            DT,
        );
        world.step(DT);
        let pair = pool.sample_rock_collision(&world, skip.then_some(id), 2.);
        if pair.is_some() {
            assert!(pool.impact.pending.is_empty());
            assert!(pool.sample_rock_collision(&world, None, 2.).is_none());
            return pair;
        }
    }
    None
}

#[test]
fn rock_work_depends_on_relative_motion_and_cannot_also_chip_the_same_bodies() {
    let hit = meeting(Vec2::ZERO, 10., false).unwrap();
    let carried = meeting(Vec2::new(22., -11.), 10., false).unwrap();
    for p in [hit, carried] {
        assert_ne!(p.faces[0].body, p.faces[1].body);
        assert!(p.faces[0].local.normal.dot(p.faces[1].local.normal) < -0.99);
        assert!((p.approach - 20.).abs() < 1e-4);
        assert!(p.work > 0. && p.work <= p.lost);
        assert!(p.work <= 0.5 * p.impulse * (p.approach - p.rebound));
    }
    assert!((hit.work - carried.work).abs() < 0.001 * hit.work);
    assert!(meeting(Vec2::ZERO, 10., true).is_none());
    assert!(meeting(Vec2::new(22., -11.), 0.75, false).is_none());
}

#[test]
fn the_wave_budget_keeps_the_strongest_independent_pairs_and_other_blocks_can_chip() {
    // Four rows collide in the same solve. The lower rows hit harder.
    let (mut world, first, mut pool) = fixture(40., 0., config());
    world.set_velocity(first.assembly.body(), Vec2::X * 16., 0., true);
    let mut rocks = vec![first];
    for i in 1..8 {
        let row = (i / 2) as f32;
        let right = i % 2 != 0;
        let position = Vec2::new(if right { 8.125 } else { 0. }, 42. + 8. * row);
        let speed = 16. - row * 2.;
        let rock = TerrainFragment::insert(
            &mut world,
            PhysicsId::new(2 + i),
            DetachedTerrain {
                terrain: rocks[0].terrain.clone(),
                parent_offset: Vec2::ZERO,
            },
            BodyMotion {
                position,
                angle: 0.,
                linear_velocity: Vec2::X * if right { -speed } else { speed },
                angular_velocity: 0.,
            },
            position,
            TerrainSpec::default(),
        )
        .unwrap();
        rocks.push(rock);
    }
    for _ in 0..8 {
        pool.capture_impact_motion(
            &world,
            rocks.iter().map(|r| (r.assembly.body(), &r.terrain)),
            DT,
        );
        world.step(DT);
        let mut control = pool.clone();
        let batch = pool.sample_rock_collisions(&world, None, 2., 3);
        if batch.pairs.is_empty() {
            continue;
        }
        assert_eq!(batch.pairs.len(), 3);
        assert!(batch.limited);
        let all = control.sample_rock_collisions(&world, None, 2., 4);
        assert_eq!(all.pairs.len(), 4);
        assert!(!all.limited);
        for (row, p) in all.pairs.iter().enumerate() {
            assert!((p.approach - (32. - 4. * row as f32)).abs() < 0.001);
            for f in &p.faces {
                assert_eq!(pool.impact.pending.contains_key(&f.body), row == 3);
            }
            if row < 3 {
                assert_eq!(batch.pairs[row].work, p.work);
            }
        }
        assert!(control.impact.pending.is_empty());
        assert!(
            pool.sample_rock_collisions(&world, None, 2., 3)
                .pairs
                .is_empty()
        );
        return;
    }
    panic!("no impact");
}

fn squeeze(drift: Vec2) -> f32 {
    let (mut world, middle, mut pool) = fixture(40., 0., config());
    let id = middle.assembly.body();
    world.set_velocity(id, drift, 0., true);
    let sides = [-1., 1.].map(|sign| {
        let pos = Vec2::new(sign * 8.125, 42.);
        TerrainFragment::insert(
            &mut world,
            PhysicsId::new(if sign < 0. { 3 } else { 4 }),
            DetachedTerrain {
                terrain: middle.terrain.clone(),
                parent_offset: Vec2::ZERO,
            },
            BodyMotion {
                position: pos,
                angle: 0.,
                linear_velocity: drift - Vec2::X * (sign * 12.),
                angular_velocity: 0.,
            },
            pos,
            TerrainSpec::default(),
        )
        .unwrap()
    });
    for _ in 0..8 {
        pool.capture_impact_motion(
            &world,
            std::iter::once(&middle)
                .chain(&sides)
                .map(|f| (f.assembly.body(), &f.terrain)),
            DT,
        );
        world.step(DT);
        let mut control = pool.clone();
        let batch = pool.sample_rock_pinches(&world, None, 2., 2);
        if batch.pairs.is_empty() {
            continue;
        }
        let single = control.clone().sample_rock_pinches(&world, None, 2., 1);
        assert_eq!(single.pairs.len(), 1);
        assert!(single.pinch.is_none());
        let reserved = control.sample_rock_pinches(&world, Some(id), 2., 3);
        assert!(reserved.pairs.is_empty() && reserved.pinch.is_none());
        let pin = batch.pinch.unwrap();
        assert_eq!(batch.pairs.len(), 1);
        let a = batch.pairs[pin.index];
        let b = pin.other;
        assert_eq!([a.faces[0].body, b.faces[0].body], [id, id]);
        assert_ne!(a.faces[1].body, b.faces[1].body);
        assert!(a.faces[0].local.normal.dot(b.faces[0].local.normal) < -0.99);
        let paid = a.work + b.work;
        assert!(paid > 0. && paid <= pin.lost + 0.001);
        assert!(pool.impact.pending.is_empty());
        assert!(
            pool.sample_rock_pinches(&world, None, 2., 3)
                .pairs
                .is_empty()
        );
        return pin.lost;
    }
    panic!("missing three-body collision");
}

#[test]
fn a_pinch_takes_two_pair_slots_and_ignores_common_translation() {
    let loss = squeeze(Vec2::ZERO);
    let moving = squeeze(Vec2::new(23., -8.));
    assert!((moving - loss).abs() < 0.001 * loss, "{moving} vs {loss}");
}

#[test]
fn settling_hash_after_capture_impact_motion_is_independent_of_insertion_order() {
    let hash_for_order = |order: [u64; 2]| {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let terrain = Terrain::generate(
            4,
            4,
            0.5,
            vec![Material {
                id: MaterialId(1),
                hardness: 100,
            }],
            |_| MaterialId(1),
        )
        .unwrap();
        let mut bodies = Vec::new();
        for id_num in order {
            let entity = PhysicsId::new(id_num);
            let body = BodyId::new(entity, BodyRole::PRIMARY);
            let col = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
            assert!(world.insert_body(
                body,
                BodySpec {
                    kind: BodyKind::Dynamic,
                    position: Vec2::new(id_num as f32 * 5.0, 0.0),
                    linear_velocity: Vec2::new(id_num as f32, -1.0),
                    ..Default::default()
                },
                &[ColliderSpec::ball(col, 0.5)],
            ));
            bodies.push(body);
        }
        let mut pool = LooseTerrain::new(config()).unwrap();
        pool.capture_impact_motion(&world, bodies.iter().map(|&b| (b, &terrain)), DT);
        pool.settling_hash()
    };

    assert_eq!(hash_for_order([1, 3]), hash_for_order([3, 1]));
}
