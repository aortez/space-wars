use super::*;

#[test]
fn cannon_quarry_runs_the_complete_lifecycle() {
    for mode in [
        engine_common::DirtMode::WeakRound,
        engine_common::DirtMode::WeakAngular,
    ] {
        let mut state = SpacewarsScenario::init_destruction_fixture(42, mode);
        let initial = material(&state);
        let mut supported_before_break = false;
        for tick in 0..1200 {
            let actions = if tick == 0 {
                vec![SpacewarsAction::set_cannon(0, true)]
            } else if tick == 1 {
                vec![SpacewarsAction::set_cannon(0, false)]
            } else {
                vec![]
            };
            SpacewarsScenario::step(&mut state, &actions, Duration::from_secs_f64(1.0 / 60.0));
            if state
                .loose_terrain()
                .unwrap()
                .cohesion_diagnostics()
                .failures
                == 0
            {
                supported_before_break |= state
                    .physics
                    .world
                    .collider_ids()
                    .filter(|c| c.entity == state.physics.ship_body(1).entity)
                    .any(|c| {
                        state.physics.world.surface_contacts(c).any(|contact| {
                            contact.collider.entity == physics::planet_entity(0)
                                && contact.normal.y > 0.5
                        })
                    });
            }
            if tick % 60 == 0 {
                let audit = state.terrain_diagnostics();
                assert!(audit.issues.is_empty(), "{:?}", audit.issues);
                assert_eq!(initial, material(&state));
            }
        }
        let audit = state.terrain_diagnostics();
        assert!(audit.cannon_hits > 0);
        assert!(audit.cohesion.failures > 0);
        assert!(audit.cohesion.irregular_failures > 0);
        assert!(audit.impact_fracture.failures > 0);
        assert!(audit.deposited_cells > 0);
        assert!(
            supported_before_break,
            "ship must first contact the unbroken bank"
        );
        assert!(
            state.ships[1]
                .position
                .distance_to(state.planets[0].position)
                < 50.0,
            "ship must reach the lower surface after the bank fails"
        );
    }
}

#[test]
fn ordinary_cannon_craters_on_curved_planets_are_inspected_and_replay() {
    for mode in [
        engine_common::DirtMode::WeakRound,
        engine_common::DirtMode::WeakAngular,
    ] {
        let mut state = SpacewarsScenario::init_curved_destruction_fixture(42, mode);
        let initial = material(&state);
        let mut replay = state.clone();
        for tick in 0..1800 {
            let actions = if [0, 480, 960].contains(&tick) {
                vec![SpacewarsAction::set_cannon(0, true)]
            } else if [1, 481, 961].contains(&tick) {
                vec![SpacewarsAction::set_cannon(0, false)]
            } else {
                vec![]
            };
            for state in [&mut state, &mut replay] {
                SpacewarsScenario::step(state, &actions, Duration::from_secs_f64(1.0 / 60.0));
            }
            if tick % 60 == 0 {
                let audit = state.terrain_diagnostics();
                assert!(audit.issues.is_empty(), "{:?}", audit.issues);
                assert_eq!(material(&state), initial);
                assert_eq!(audit.motion_hash, replay.terrain_diagnostics().motion_hash);
                assert_eq!(
                    SpacewarsScenario::observe(&state).payload,
                    SpacewarsScenario::observe(&replay).payload
                );
            }
        }
        let audit = state.terrain_diagnostics();
        assert_eq!(audit.cannon_hits, 3);
        assert!(audit.cohesion.irregular_held_checks > 0);
        // A detected undercut is not automatically a failure: these short
        // crater roofs carry too little moment in the planet's lower gravity.
        assert_eq!(audit.cohesion.failures, 0);
    }
}

#[test]
fn clump_impact_uses_next_material_boundary_and_replays_on_a_rotating_planet() {
    use engine_rapier::{terrain::ImpactFractureConfig, world::BodyMotion};
    use engine_terrain::DetachedTerrain;
    for shape in [
        engine_rapier::terrain::GrainShape::Round,
        engine_rapier::terrain::GrainShape::Hexagon,
    ] {
        let mut state = SpacewarsScenario::init_terrain_fixture(42);
        state
            .enable_loose_terrain(LooseTerrainConfig {
                shape,
                impact_fracture: Some(ImpactFractureConfig::default()),
                ..Default::default()
            })
            .unwrap();
        state.planets[0].wrapper_omega = 0.04;
        step(&mut state);
        let normal = Vec2::new(-0.8, 0.6);
        let planet = &state.planets[0];
        let position = planet.position + normal * (planet.radius + 10.0);
        let id = PhysicsId::new(state.terrain.next_fragment);
        state.terrain.next_fragment += 1;
        let terrain = Terrain::generate(
            12,
            8,
            1.0,
            vec![Material {
                id: ROCK,
                hardness: 100,
            }],
            |c| {
                if (2..10).contains(&c.x) && (2..6).contains(&c.y) {
                    ROCK
                } else {
                    MaterialId::VOID
                }
            },
        )
        .unwrap();
        let fragment = TerrainFragment::insert(
            &mut state.physics.world,
            id,
            DetachedTerrain {
                terrain,
                parent_offset: Vec2::ZERO,
            },
            BodyMotion {
                position,
                angle: libm::atan2f(normal.y, normal.x) - std::f32::consts::FRAC_PI_2,
                linear_velocity: -normal * 30.0,
                angular_velocity: 0.0,
            },
            position,
            engine_rapier::terrain::TerrainSpec {
                surface: state.terrain.surface,
                ..physics::terrain_spec()
            },
        )
        .unwrap();
        state.terrain.fragments.insert(id.value(), fragment);
        state.physics.terrain_fragments.insert(id.value());
        state.physics.material_queries_dirty = true;
        let initial = material(&state);
        for _ in 0..120 {
            step(&mut state);
            if state.loose_terrain().unwrap().impact_diagnostics().pending > 0 {
                break;
            }
        }
        let d = state.loose_terrain().unwrap().impact_diagnostics();
        assert!(d.pending > 0, "real planetary impact: {d:?}");
        assert_eq!(d.failures, 0, "publish on the next tick");
        let mut replay = state.clone();
        for _ in 0..90 {
            step(&mut state);
            step(&mut replay);
            assert_eq!(observation(&state).payload, observation(&replay).payload);
            assert_eq!(
                state.physics.snapshot_bytes(),
                replay.physics.snapshot_bytes()
            );
            assert_eq!(material(&state), initial);
            let audit = state.terrain_diagnostics();
            assert!(audit.issues.is_empty(), "{:?}", audit.issues);
        }
        assert!(state.loose_terrain().unwrap().impact_diagnostics().failures > 0);
        assert!(
            !state.physics.material_queries_dirty,
            "ordinary queries refreshed"
        );
    }
}

fn material(state: &SpacewarsState) -> BTreeMap<MaterialId, u64> {
    let mut quantities = BTreeMap::new();
    for field in state
        .terrain
        .planets
        .values()
        .map(|p| &p.field)
        .chain(state.terrain.fragments.values().map(|f| &f.terrain))
    {
        for cell in field
            .cells()
            .iter()
            .filter(|c| c.material != MaterialId::VOID)
        {
            *quantities.entry(cell.material).or_default() += 1;
        }
    }
    for quantity in state.loose_terrain().unwrap().quantities() {
        *quantities.entry(quantity.material).or_default() += quantity.cells;
    }
    quantities
}

#[test]
fn undercut_rotating_planet_uses_shared_cohesion_and_registry_for_blasts_and_mining() {
    use engine_rapier::terrain::{CohesionConfig, GrainShape};
    for surface in [TerrainSurface::Blocks, TerrainSurface::Interpolated] {
        for (shape, strength, mining) in [
            (GrainShape::Round, 0.0, false),
            (GrainShape::Hexagon, 0.0, true),
            (GrainShape::Round, 1_000_000.0, false),
        ] {
            let mut state = SpacewarsScenario::init_terrain_fixture(42);
            state
                .enable_loose_terrain(LooseTerrainConfig {
                    shape,
                    cohesion: Some(CohesionConfig {
                        strength,
                        ..Default::default()
                    }),
                    ..Default::default()
                })
                .unwrap();
            state.planets[0].wrapper_angle = 0.73;
            state.planets[0].wrapper_omega = 0.04;
            let planet = state.terrain.planets.get_mut(&0).unwrap();
            planet.field = Terrain::generate(
                129,
                129,
                1.0,
                vec![Material {
                    id: ROCK,
                    hardness: 100,
                }],
                |c| {
                    let x = c.x - 64;
                    let y = c.y - 64;
                    if x * x + y * y <= 49 * 49
                        || ((-10..=0).contains(&x) && (0..=55).contains(&y))
                        || ((1..=8).contains(&x) && (52..=55).contains(&y))
                        || ((7..=8).contains(&x) && (0..=51).contains(&y))
                    {
                        ROCK
                    } else {
                        MaterialId::VOID
                    }
                },
            )
            .unwrap();
            state.physics.world.remove_entity(physics::planet_entity(0));
            state.terrain.surface = surface;
            planet.geometry = TerrainGeometry::with_surface(&planet.field, surface);
            planet.assembly = TerrainAssembly::insert(
                &mut state.physics.world,
                physics::planet_entity(0),
                BodySpec {
                    kind: BodyKind::KinematicPosition,
                    position: state.planets[0].position,
                    angle: state.planets[0].wrapper_angle,
                    ..Default::default()
                },
                &planet.field,
                &planet.geometry,
                engine_rapier::terrain::TerrainSpec {
                    surface,
                    ..physics::terrain_spec()
                },
            )
            .unwrap();
            planet.hash = planet.field.hash();
            // This isolated ledge has no service footing or actor load.
            planet.footing = [CellCoord::new(64, 64); 3];
            planet.supported = true;
            state.physics.add_spaceport_sensor(0, &state.planets[0]);
            state.physics.material_queries_dirty = true;
            step(&mut state);
            let initial = state.terrain_diagnostics().occupied_cells;
            for x in 7..=8 {
                let edit = TerrainEdit {
                    brush: Brush::Capsule {
                        start: CellCoord::new(x + 64, 49 + 64),
                        end: CellCoord::new(x + 64, 51 + 64),
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                };
                if mining {
                    state.queue_planet_edit(0, edit).unwrap();
                } else {
                    state.queue_test_blast(
                        edit,
                        RadialImpulse {
                            center: Vec2::new(7.0, 50.0),
                            radius: 1.0,
                            speed: 0.0,
                        },
                    );
                }
            }
            step(&mut state);
            let mut replay = state.clone();
            for tick in 0..180 {
                step(&mut state);
                step(&mut replay);
                if tick % 30 == 0 {
                    let audit = state.terrain_diagnostics();
                    assert!(audit.issues.is_empty(), "{:?}", audit.issues);
                    assert_eq!(
                        initial,
                        audit.occupied_cells + audit.loose_cells as u64 + audit.removed_cells
                    );
                    assert_eq!(observation(&state).payload, observation(&replay).payload);
                    assert_eq!(
                        state.physics.snapshot_bytes(),
                        replay.physics.snapshot_bytes()
                    );
                }
            }
            let audit = state.terrain_diagnostics();
            assert_eq!(
                audit.cohesion.failures,
                u64::from(strength == 0.0),
                "{surface:?} {shape:?} {audit:?}"
            );
            if strength == 0.0 {
                assert_eq!(audit.cohesion.released_cells, 32);
                assert!(audit.fragments > 0);
            } else {
                assert!(audit.cohesion.held_checks > 0);
            }
            assert_eq!(audit.removed_cells, if mining { 6 } else { 0 });
        }
    }
}

fn enabled(surface: TerrainSurface, limit: usize) -> SpacewarsState {
    enabled_shape(surface, limit, engine_rapier::terrain::GrainShape::Round)
}

fn enabled_shape(
    surface: TerrainSurface,
    limit: usize,
    shape: engine_rapier::terrain::GrainShape,
) -> SpacewarsState {
    let mut state = fixture();
    state.physics.world.remove_entity(physics::planet_entity(0));
    state.terrain.planets.clear();
    state.terrain.surface = surface;
    state.enable_planet_terrain(0).unwrap();
    state
        .enable_loose_terrain(LooseTerrainConfig {
            max_grains: limit,
            shape,
            ..Default::default()
        })
        .unwrap();
    step(&mut state);
    state
}

fn fire(state: &mut SpacewarsState) {
    let center = state.planets[0].position;
    let angle = state.planets[0].wrapper_angle;
    let up = Vec2::Y.rotate_radians(angle);
    state.ships[0].position = center + Vec2::new(150.0, 100.0);
    state.debris.push(DebrisState::new_shell(
        0,
        0,
        center + up * 85.0,
        -up * 1800.0,
        angle,
    ));
    let before = state.terrain_cannon_hits();
    for _ in 0..10 {
        step(state);
        if state.terrain_cannon_hits() > before {
            return;
        }
    }
    panic!("physical cannon missed terrain");
}

#[test]
fn physical_cannon_releases_material_on_rotating_surfaces_and_replays() {
    for surface in [
        TerrainSurface::Blocks,
        TerrainSurface::Contour,
        TerrainSurface::Interpolated,
    ] {
        let mut state = enabled(surface, 192);
        state.planets[0].wrapper_angle = 0.73;
        state.planets[0].wrapper_omega = 0.04;
        step(&mut state);
        let initial = material(&state);
        fire(&mut state);
        assert_eq!(state.loose_terrain().unwrap().len(), 0);
        assert_eq!(state.terrain.pending.len(), 1);
        let mut checkpoint = state.clone();
        for _ in 0..120 {
            step(&mut state);
            step(&mut checkpoint);
            let audit = state.terrain_diagnostics();
            assert!(audit.issues.is_empty(), "{:?}", audit.issues);
            assert!(audit.loose_cells > 0 && audit.loose_cells <= 113);
            assert_eq!(audit.removed_cells, 0);
            assert_eq!(material(&state), initial);
            assert_eq!(
                observation(&state).payload,
                observation(&checkpoint).payload
            );
            assert_eq!(
                state.physics.snapshot_bytes(),
                checkpoint.physics.snapshot_bytes()
            );
        }
        assert!(
            state
                .planet_terrain(0)
                .unwrap()
                .cells()
                .iter()
                .any(|c| c.material == ORE && c.durability == 20)
        );
    }
}

#[test]
fn disturbed_rotating_planet_slumps_in_local_gravity_and_replays() {
    for shape in [
        engine_rapier::terrain::GrainShape::Round,
        engine_rapier::terrain::GrainShape::Hexagon,
    ] {
        let mut state = SpacewarsScenario::init_terrain_fixture(42);
        state
            .enable_loose_terrain(LooseTerrainConfig {
                shape,
                slumping: Some(Default::default()),
                ..Default::default()
            })
            .unwrap();
        state.planets[0].wrapper_angle = 0.73;
        step(&mut state);
        let initial = material(&state);
        let field = state.planet_terrain(0).unwrap();
        let local = Vec2::new(14.0, 58.0);
        let center = field.local_to_cell(local).unwrap();
        state.queue_test_blast(
            TerrainEdit {
                brush: Brush::Circle { center, radius: 3 },
                mode: EditMode::Remove,
            },
            RadialImpulse {
                center: local,
                radius: 5.0,
                speed: 0.0,
            },
        );
        step(&mut state);
        let mut replay = state.clone();
        for tick in 0..600 {
            step(&mut state);
            step(&mut replay);
            if tick % 30 == 0 {
                let audit = state.terrain_diagnostics();
                assert!(audit.issues.is_empty(), "{:?}", audit.issues);
                assert_eq!(material(&state), initial);
                assert_eq!(observation(&state).payload, observation(&replay).payload);
                assert_eq!(
                    state.physics.snapshot_bytes(),
                    replay.physics.snapshot_bytes()
                );
            }
        }
        assert!(
            state
                .loose_terrain()
                .unwrap()
                .slumping_diagnostics()
                .released_cells
                > 0
        );
    }
}

#[test]
fn full_pool_rejects_damage_atomically_but_keeps_mining_operational() {
    let mut state = enabled(TerrainSurface::Blocks, 1);
    fire(&mut state);
    let original = state.planet_terrain(0).unwrap().clone();
    let world = state.physics.snapshot_bytes();
    let next = state.terrain.next_fragment;
    commit(&mut state);
    assert_eq!(state.terrain.rejected_releases, 1);
    assert_eq!(state.planet_terrain(0).unwrap(), &original);
    assert_eq!(state.physics.snapshot_bytes(), world);
    assert_eq!(state.terrain.next_fragment, next);
    assert!(state.loose_terrain().unwrap().is_empty());
    fire(&mut state);
    cut(&mut state, Vec2::ZERO, Vec2::ZERO, 0);
    commit(&mut state);
    assert_eq!(state.terrain_removed_cells(), 1);
    assert_eq!(state.terrain.rejected_releases, 2);
    assert!(state.loose_terrain().unwrap().is_empty());
    assert!(state.terrain_diagnostics().issues.is_empty());
}

#[test]
fn saturated_crater_keeps_each_impulse_in_rotating_world_coordinates() {
    use engine_rapier::terrain::GrainShape;
    for surface in [
        TerrainSurface::Blocks,
        TerrainSurface::Contour,
        TerrainSurface::Interpolated,
    ] {
        for shape in [GrainShape::Round, GrainShape::Hexagon] {
            for free_slots in [0, 1] {
                let mut state = enabled_shape(surface, 5 + free_slots, shape);
                state.planets[0].wrapper_angle = 0.73;
                state.planets[0].wrapper_omega = 0.04;
                step(&mut state);
                let initial = material(&state);
                let center = state
                    .planet_terrain(0)
                    .unwrap()
                    .local_to_cell(Vec2::ZERO)
                    .unwrap();
                state.queue_test_blast(
                    TerrainEdit {
                        brush: Brush::Circle { center, radius: 1 },
                        mode: EditMode::Remove,
                    },
                    RadialImpulse {
                        center: Vec2::ZERO,
                        radius: 5.0,
                        speed: 0.0,
                    },
                );
                commit(&mut state);
                assert_eq!(state.loose_terrain().unwrap().len(), 5);
                let local = Vec2::new(14.0, 58.0);
                let planet = state
                    .physics
                    .world
                    .motion(state.physics.planet_body(0))
                    .unwrap();
                let point = planet.position + local.rotate_radians(planet.angle);
                let up = Vec2::Y.rotate_radians(planet.angle);
                let bodies = state
                    .loose_terrain()
                    .unwrap()
                    .iter()
                    .map(|g| g.body())
                    .collect::<Vec<_>>();
                for (i, &body) in bodies.iter().enumerate() {
                    let offset = if i == 4 { 10.0 } else { 1.0 + i as f32 };
                    state
                        .physics
                        .world
                        .set_pose(body, point + up * offset, 0.0, true);
                    state
                        .physics
                        .world
                        .set_velocity(body, Vec2::ZERO, 0.0, true);
                }
                let center = state
                    .planet_terrain(0)
                    .unwrap()
                    .local_to_cell(local)
                    .unwrap();
                // Two distinct impacts in one batch: both impulses survive a
                // refused transfer, while overlapping cells are counted once.
                for _ in 0..2 {
                    state.queue_test_blast(
                        TerrainEdit {
                            brush: Brush::Circle { center, radius: 3 },
                            mode: EditMode::Remove,
                        },
                        RadialImpulse {
                            center: local,
                            radius: 5.0,
                            speed: 10.0,
                        },
                    );
                }
                let field = state.planet_terrain(0).unwrap().clone();
                let next_id = state.terrain.next_fragment;
                let registry = state.physics.terrain_fragments.clone();
                let before = bodies
                    .iter()
                    .map(|&b| state.physics.world.motion(b).unwrap())
                    .collect::<Vec<_>>();
                let mut replay = state.clone();
                commit(&mut state);
                commit(&mut replay);
                assert_eq!(state.terrain.rejected_releases, 2);
                let capacity = state.terrain_diagnostics().last_capacity_rejection.unwrap();
                assert_eq!(capacity.available, free_slots);
                assert!(!capacity.fits());
                assert_eq!(state.terrain_diagnostics().loose_available, free_slots);
                assert_eq!(state.planet_terrain(0).unwrap(), &field);
                assert_eq!(state.terrain.next_fragment, next_id);
                assert_eq!(state.physics.terrain_fragments, registry);
                assert_eq!(material(&state), initial);
                for (i, &body) in bodies.iter().enumerate() {
                    let after = state.physics.world.motion(body).unwrap();
                    assert_eq!(after.position, before[i].position);
                    assert_eq!(after.angle, before[i].angle);
                    if i == 4 {
                        assert_eq!(after, before[i]);
                    } else {
                        let offset = state.physics.world.center_of_mass(body).unwrap() - point;
                        let expected =
                            offset / offset.length() * (20.0 * (1.0 - offset.length() / 5.0));
                        assert!(
                            after.linear_velocity.distance_to(expected) < 0.0001,
                            "{shape:?} {surface:?}: {after:?}"
                        );
                    }
                }
                for _ in 0..30 {
                    step(&mut state);
                    step(&mut replay);
                }
                assert_eq!(observation(&state).payload, observation(&replay).payload);
                assert_eq!(
                    state.physics.snapshot_bytes(),
                    replay.physics.snapshot_bytes()
                );
                assert_eq!(material(&state), initial);
                let audit = state.terrain_diagnostics();
                assert!(audit.issues.is_empty(), "{:?}", audit.issues);
            }
        }
    }
}

#[test]
fn settled_cells_reenter_the_rotating_planet_and_retired_grains_leave_every_registry() {
    let mut state = enabled(TerrainSurface::Interpolated, 1);
    state.planets[0].wrapper_omega = 0.04;
    let initial = material(&state);
    let center = state
        .planet_terrain(0)
        .unwrap()
        .local_to_cell(Vec2::ZERO)
        .unwrap();
    let original = state.planet_terrain(0).unwrap().cell(center).unwrap();
    for cycle in 1..=3 {
        state.terrain.pending.push(PendingEdit {
            body: physics::planet_entity(0),
            edit: TerrainEdit {
                brush: Brush::Circle { center, radius: 0 },
                mode: EditMode::Remove,
            },
            blast: Some(RadialImpulse {
                center: Vec2::ZERO,
                radius: 2.0,
                speed: 0.0,
            }),
        });
        step(&mut state);
        let id = state.loose_terrain().unwrap().iter().next().unwrap().id();
        let mut replay = state.clone();
        for _ in 0..120 {
            step(&mut state);
            step(&mut replay);
            assert_eq!(observation(&state).payload, observation(&replay).payload);
        }
        assert_eq!(state.loose_terrain().unwrap().deposited_cells(), cycle);
        assert!(state.loose_terrain().unwrap().is_empty());
        assert!(!state.physics.terrain_fragments.contains(&id.value()));
        assert!(!state.physics.world.contains_entity(id));
        assert_eq!(
            state.planet_terrain(0).unwrap().cell(center),
            Some(original)
        );
        assert_eq!(material(&state), initial);
        let audit = state.terrain_diagnostics();
        assert!(audit.issues.is_empty(), "{:?}", audit.issues);
        assert_eq!(audit.removed_cells, 0);
    }
}

#[test]
fn ordered_mining_and_impact_share_one_split_and_do_not_double_count() {
    for mining_first in [true, false] {
        let mut state = enabled(TerrainSurface::Interpolated, 192);
        let before = remaining(&state);
        let edit = TerrainEdit {
            brush: Brush::Circle {
                center: state
                    .planet_terrain(0)
                    .unwrap()
                    .local_to_cell(Vec2::ZERO)
                    .unwrap(),
                radius: 1,
            },
            mode: EditMode::Remove,
        };
        let release = PendingEdit {
            body: physics::planet_entity(0),
            edit,
            blast: Some(RadialImpulse {
                center: Vec2::ZERO,
                radius: 3.0,
                speed: 0.0,
            }),
        };
        let mining = PendingEdit {
            blast: None,
            ..release
        };
        state.terrain.pending = if mining_first {
            vec![mining, release]
        } else {
            vec![release, mining]
        };
        commit(&mut state);
        let audit = state.terrain_diagnostics();
        assert!(audit.issues.is_empty(), "{:?}", audit.issues);
        assert_eq!(
            audit.occupied_cells + audit.removed_cells + audit.loose_cells as u64,
            before as u64
        );
        assert_eq!(audit.loose_cells, if mining_first { 0 } else { 5 });
        assert_eq!(audit.removed_cells, if mining_first { 5 } else { 0 });
    }
}

#[test]
fn releasing_base_footing_disables_existing_services() {
    let mut state = enabled(TerrainSurface::Blocks, 192);
    state.ships[0].position = spaceport_docking_anchor(&state.planets[0]);
    state.ships[0].set_brake(1.0);
    for _ in 0..5 {
        step(&mut state);
    }
    assert!(state.physics.ship_is_constrained(0));
    cut(&mut state, Vec2::new(58.0, -5.0), Vec2::new(58.0, 5.0), 4);
    state.terrain.pending[0].blast = Some(RadialImpulse {
        center: Vec2::new(58.0, 0.0),
        radius: 10.0,
        speed: 0.0,
    });
    step(&mut state);
    assert!(!state.planet_base_supported(0));
    assert!(!state.physics.ship_is_constrained(0));
    assert!(state.spaceport_contacts.is_empty());
    assert_eq!(state.terrain_removed_cells(), 0);
    assert!(!state.loose_terrain().unwrap().is_empty());
    assert!(state.terrain_diagnostics().issues.is_empty());
}

#[test]
fn real_shell_hitting_loose_dirt_is_consumed_and_reblasts_existing_material() {
    let mut state = enabled(TerrainSurface::Blocks, 192);
    fire(&mut state);
    commit(&mut state);
    let initial = material(&state);
    let body = state.loose_terrain().unwrap().iter().next().unwrap().body();
    let at = state.planets[0].position + Vec2::new(-120.0, 0.0);
    state.physics.world.set_pose(body, at, 0.0, true);
    state
        .physics
        .world
        .set_velocity(body, Vec2::ZERO, 0.0, true);
    state.debris.push(DebrisState::new_shell(
        0,
        0,
        at + Vec2::Y * 5.0,
        -Vec2::Y * 300.0,
        0.0,
    ));
    for _ in 0..5 {
        step(&mut state);
        if !state.terrain.pending_blasts.is_empty() {
            break;
        }
    }
    assert_eq!(state.terrain.pending_blasts.len(), 1);
    assert_eq!(state.terrain_cannon_hits(), 2);
    let before = state.physics.world.motion(body).unwrap().linear_velocity;
    commit(&mut state);
    let after = state.physics.world.motion(body).unwrap().linear_velocity;
    assert!(after.distance_to(before) > 1.0);
    assert_eq!(material(&state), initial);
    for _ in 0..5 {
        step(&mut state);
    }
    assert_eq!(state.terrain_cannon_hits(), 2);
    assert!(state.terrain_diagnostics().issues.is_empty());
}

#[test]
fn rotating_roof_cannon_cut_uses_shared_strength_and_retains_all_material() {
    use engine_common::DirtMode;
    for (mode, weak, enabled) in [
        (DirtMode::Round, false, false),
        (DirtMode::Angular, false, false),
        (DirtMode::WeakRound, true, true),
        (DirtMode::WeakAngular, true, true),
        (DirtMode::StrongRound, false, true),
        (DirtMode::StrongAngular, false, true),
    ] {
        let mut state = SpacewarsScenario::init_roof_fixture(42, mode);
        let initial = material(&state);
        let sound = state.terrain.planets[&0]
            .field
            .roof_span(CellCoord::new(72, 124), Vec2::new(0.0, -11.3), 500.0)
            .unwrap();
        assert!(!sound.overloaded(), "uncut weak roof holds");
        let mut quiet_samples = 0;
        let mut grain_samples = 0;
        for tick in 0..1800 {
            let actions = match tick {
                0 => vec![SpacewarsAction::set_cannon(0, true)],
                1 => vec![SpacewarsAction::set_cannon(0, false)],
                _ => vec![],
            };
            SpacewarsScenario::step(&mut state, &actions, Duration::from_secs_f64(1.0 / 60.0));
            if tick % 60 == 0 {
                let audit = state.terrain_diagnostics();
                assert!(audit.issues.is_empty(), "{:?}", audit.issues);
                assert_eq!(initial, material(&state));
            }
            if weak && tick >= 1200 && tick % 60 == 59 {
                let world = &state.physics.world;
                let ground = state.terrain.planets[&0].assembly.body();
                let spin = world.motion(ground).unwrap().angular_velocity;
                for grain in state.loose_terrain().unwrap().iter() {
                    let motion = world.motion(grain.body()).unwrap();
                    let support_velocity =
                        world.velocity_at_point(ground, motion.position).unwrap();
                    let threshold = grain.cell_size() * 0.2;
                    grain_samples += 1;
                    quiet_samples += usize::from(
                        motion.linear_velocity.distance_to(support_velocity) <= threshold
                            && (motion.angular_velocity - spin).abs() * grain.radius() <= threshold,
                    );
                }
            }
        }
        let audit = state.terrain_diagnostics();
        assert_eq!(audit.cannon_hits, 1);
        if weak {
            assert_eq!(audit.cohesion.roof_failures, 1);
            assert!(audit.cohesion.failures > audit.cohesion.roof_failures);
            assert!(audit.impact_fracture.failures > 0);
            // The loaded pile must become quiet in the rotating ground's frame.
            // Packing may still reject it, so this does not force deposition.
            assert!(grain_samples > 0);
            assert!(
                quiet_samples * 100 > grain_samples * 90,
                "{mode:?}: {quiet_samples}/{grain_samples}"
            );
        } else {
            assert_eq!(audit.cohesion.failures, 0);
            if enabled {
                assert!(audit.cohesion.roof_held_checks > 0);
            }
        }
    }
}
