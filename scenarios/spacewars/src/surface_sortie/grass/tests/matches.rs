use super::*;

fn ordinary(seed: u64) -> SurfaceSortieState {
    let mut game = SurfaceSortieScenario::init_material_match(seed);
    game.enable_seeded_atmospheres(seed);
    game.enable_seeded_planet_water(seed);
    game
}

#[test]
fn sparse_patches_preserve_ore_surface_and_spawns_and_start_with_finite_stores() {
    #[cfg(feature = "plant-qualification")]
    let seeds = 0..128;
    #[cfg(not(feature = "plant-qualification"))]
    let seeds = (0..16).chain([23, 42, 79]);
    let surveyed = seeds.clone().count();
    let mut full = 0;
    let mut bare = 0;
    let mut max_refusals = 0;
    for seed in seeds {
        let mut game = ordinary(seed);
        let mut plain = game.clone();
        let mut grass = game.clone();
        grass.plant_match(false, MatchClimate::Varied);
        game.enable_match_plants();
        let setup = game.match_planting().unwrap().clone();
        assert_eq!(setup.patches.len(), 2, "seed {seed} {setup:?}");
        let control = grass.match_planting().unwrap();
        assert_eq!(setup.patches, control.patches);
        assert_eq!(setup.barren, control.barren);
        bare += setup.barren.len();
        assert_eq!(setup.barren.len() + setup.skipped_planets.len(), 1);
        let covered: BTreeSet<_> = setup
            .patches
            .iter()
            .map(|p| p.planet)
            .chain(setup.barren.iter().map(|p| p.planet))
            .chain(setup.skipped_planets.iter().copied())
            .collect();
        assert_eq!(covered, BTreeSet::from([0, 1, 2]));
        assert_eq!(setup.rejected_sites, control.rejected_sites);
        assert_ne!(setup.hash, control.hash);
        let pairs = setup.moss.len();
        assert!((2..=3).contains(&pairs), "seed {seed} {setup:?}");
        full += usize::from(pairs == 3);
        max_refusals = max_refusals.max(setup.moss_rejected_sites);
        if seed == 79 {
            // Both grass beds face the reserved approach. The rock sites remain available.
            assert_eq!(pairs, 2);
            assert!(setup.moss.iter().all(|p| p.material == ROCK.0));
        }
        assert!(setup.moss_rejected_sites + pairs <= 522);
        assert_eq!(
            setup
                .moss
                .iter()
                .map(|p| p.planet)
                .collect::<BTreeSet<_>>()
                .len(),
            2
        );
        assert_ne!(setup.patches[0].planet, setup.patches[1].planet);
        assert!(setup.rejected_sites <= 3 * 4 * 25 * 2);
        assert_eq!(game.planets(), plain.planets());
        assert_eq!(game.atmosphere_profiles(), plain.atmosphere_profiles());
        assert_eq!(game.wet_planet_indices(), plain.wet_planet_indices());
        for i in 0..2 {
            assert_eq!(game.world.ships[i].position, plain.world.ships[i].position);
        }
        let mut changed = 0;
        for planet in 0..3 {
            let before = plain.planet_terrain(planet).unwrap();
            let after = game.planet_terrain(planet).unwrap();
            assert_eq!(after, grass.planet_terrain(planet).unwrap());
            assert!(before.material(SOIL.id).is_none());
            if let Some(site) = setup.patches.iter().find(|p| p.planet == planet) {
                assert_eq!(site.terrain_hash, after.hash());
                assert_eq!(site.sizes, [6, 2, 6, 0, 0, 0]);
                assert_eq!(site.reserves, [84; 3]);
            } else if let Some(site) = setup.barren.iter().find(|p| p.planet == planet) {
                assert_eq!(site.terrain_hash, after.hash());
                let local = Site {
                    origin: CellCoord::new(site.origin[0], site.origin[1]),
                    up: site.up,
                };
                for across in -HALF_WIDTH..=HALF_WIDTH {
                    assert_eq!(
                        after.cell(local.cell(across, 1)).unwrap().material,
                        MaterialId::VOID
                    );
                    for depth in [0, -1] {
                        let c = local.cell(across, depth);
                        assert_eq!(after.cell(c).unwrap().material, SOIL.id);
                    }
                }
            } else {
                assert_eq!(before, after);
                continue;
            }
            for (a, b) in before.cells().iter().zip(after.cells()) {
                if a != b {
                    assert_eq!(a.material, ROCK);
                    assert_eq!((b.material, b.durability), (SOIL.id, SOIL.hardness));
                    changed += 1;
                }
            }
        }
        assert_eq!(changed, 28 + 14 * setup.barren.len());
        let o = game.grass_observation().unwrap();
        assert_eq!(
            (o.tick, o.contacts, o.tissues.len(), o.connections.len()),
            (0, 6, 16 + 2 * pairs, 14 + pairs)
        );
        assert!(
            o.tissues
                .starts_with(&grass.grass_observation().unwrap().tissues)
        );
        let m = o.moss.as_ref().unwrap();
        assert_eq!(m.patches, setup.moss);
        assert_eq!(m.skipped_materials.len() + pairs, 3);
        assert_eq!(m.accepted, [0; 3]);
        for patch in &m.patches {
            assert!([SOIL.id.0, ROCK.0].contains(&patch.material));
            assert_eq!(patch.reserves, [24; 3]);
            assert_eq!(patch.tissues.len(), 2);
            for id in &patch.tissues {
                let t = o.tissues.iter().find(|t| t.id == *id).unwrap();
                assert_eq!((t.role, t.size, t.stores), (Role::Moss, 1, [12; 3]));
                assert_eq!(
                    t.support,
                    Some(physics::planet_entity(patch.planet).value())
                );
                assert!(
                    !game
                        .world
                        .is_world_point_wet(patch.planet, t.pose.position, 0.5),
                    "wet moss on seed {seed} at {patch:?}"
                );
                let s = m.surfaces.iter().find(|s| s.tissue == *id).unwrap();
                assert_eq!(s.material, patch.material);
                assert!(!s.buried);
            }
        }
        assert!(o.tissues.iter().all(|t| t.health == 100));
        assert_eq!(
            o.tissues.iter().map(|t| t.stores[2]).sum::<u64>(),
            168 + 24 * pairs as u64
        );
        assert_eq!((o.growth, o.accepted, o.energy), ([0; 3], [0; 3], 0));
        assert!(game.cut_grass_bed().is_err());
        assert!(game.split_grass_bed().is_err());
        assert!(game.place_grass_tank(0.).is_none());
        game.enable_match_plants();
        assert_eq!(game.grass_observation().unwrap(), o);
        advance(&mut plain, 60);
        assert!(plain.match_planting().is_none() && plain.grass_observation().is_none());
        assert!(
            plain.world.grass_damage.is_none() && plain.world.terrain.plant_transfers.is_none()
        );
        advance(&mut game, 60);
        let o = game.grass_observation().unwrap();
        assert_eq!(
            o.sunlight.unwrap().status,
            SunStatus::Sampled,
            "seed {seed}"
        );
        assert_eq!(o.detached, 0);
        assert_eq!(game.garrison(), plain.garrison());
        assert_eq!(
            game.seat_owned_planet_counts(),
            plain.seat_owned_planet_counts()
        );
    }
    println!("{bare}/{surveyed} worlds with a bare strip");
    println!("{full}/{surveyed} worlds with three moss pairs, at most {max_refusals} refusals");
    // Keep three pairs typical without forcing the last patch onto unsuitable ground.
    assert!(full * 10 >= surveyed * 9);
}

#[test]
fn occupied_world_reports_skips_without_installing_soil_or_queries() {
    let mut game = ordinary(7);
    let center = Vec2::splat(game.world.config.universe_radius as f32);
    block(&mut game.world, 95200, center, center.x);
    game.enable_match_plants();
    let setup = game.match_planting().unwrap();
    assert!(setup.patches.is_empty() && setup.moss.is_empty() && setup.barren.is_empty());
    assert_eq!(setup.skipped_planets.len(), 3);
    assert_eq!(setup.rejected_sites, 3 * 4 * 25 * 2);
    assert!(game.grass.is_none());
    for planet in 0..3 {
        assert!(
            game.planet_terrain(planet)
                .unwrap()
                .material(SOIL.id)
                .is_none()
        );
    }
}

#[test]
fn light_drives_paid_growth_in_a_match_and_short_nights_are_survivable() {
    let mut game = ordinary(42);
    game.enable_match_plants();
    let start = game.match_planting().unwrap().clone();
    let mut saw_day = false;
    let mut saw_night = false;
    let mut paid = 0;
    let mut peak = 0;
    let mut moss_cells = 2 * start.moss.len();
    let mut moss_cost = 0;
    let mut shaded = false;
    for second in 1..=60 {
        advance(&mut game, 60);
        let o = game.grass_observation().unwrap();
        assert_eq!(o.tick, second);
        let light = o.sunlight.unwrap();
        assert_eq!(light.status, SunStatus::Sampled);
        assert_eq!(light.step, second * 60);
        saw_day |= o.energy > 0;
        saw_night |= o.energy == 0 && o.tissues.iter().any(|t| t.shade_seconds > 0);
        let m = o.moss.as_ref().unwrap();
        if m.surfaces.len() > moss_cells {
            assert_eq!(m.surfaces.len(), moss_cells + 1);
            assert_eq!(o.growth, [20; 3]);
            moss_cells += 1;
            moss_cost += 20;
        }
        assert!(m.surfaces.len() <= 21 && m.neighbor_checks <= 84);
        for patch in &start.patches {
            let body = Some(physics::planet_entity(patch.planet).value());
            assert!(o.tissues.iter().filter(|t| t.support == body).count() <= 21);
        }
        shaded |= o
            .tissues
            .iter()
            .any(|t| t.role == Role::Moss && t.shade_seconds > 0);
        paid += o.growth[2];
        peak = peak.max(o.tissues.iter().filter(|t| t.role == Role::Shoot).count());
        assert!(o.tissues.len() <= 42 && o.tissues.iter().all(|t| t.health == 100));
        assert_eq!(game.match_planting(), Some(&start));
    }
    let o = game.grass_observation().unwrap();
    assert_eq!(o.tissues.len(), 42);
    assert!(shaded && moss_cost > 0 && paid > moss_cost);
    assert!(o.moss.unwrap().simultaneous > 0);
    assert!(
        saw_day && saw_night && peak > 6 && paid > 0,
        "{saw_day} {saw_night} {peak} {paid}"
    );
}

#[test]
fn pause_clone_and_dirt_options_keep_one_clock_and_identical_admission() {
    let mut reference = None;
    for mode in [None, Some(DirtMode::Round), Some(DirtMode::Angular)] {
        let mut game = ordinary(7);
        if let Some(mode) = mode {
            game.enable_dirt_mode(mode);
        }
        game.enable_match_plants();
        assert_eq!(
            reference.get_or_insert_with(|| game.match_planting().unwrap().clone()),
            game.match_planting().unwrap()
        );
        advance(&mut game, 95);
        let before = game.grass_observation().unwrap();
        let mut replay = game.clone();
        SurfaceSortieScenario::step(&mut game, &[], Duration::ZERO);
        for player in [0, 1, 0] {
            let _ = SurfaceSortieScenario::player_frame(&game, player);
        }
        assert_eq!(game.grass_observation().unwrap(), before);
        advance(&mut game, 86);
        advance(&mut replay, 86);
        assert_eq!(game.grass_observation().unwrap().tick, 3);
        assert_eq!(game.match_planting(), replay.match_planting());
        assert_eq!(game.grass_observation(), replay.grass_observation());
    }
}

#[test]
fn five_planet_matches_still_have_only_two_planted_planets_and_one_light_batch() {
    let mut game = SurfaceSortieScenario::init_material_match_roster(
        7,
        match_rules::MatchRoster::free_for_all(4),
    );
    game.enable_match_plants();
    let setup = game.match_planting().unwrap();
    assert_eq!(setup.patches.len(), 2);
    assert_eq!(setup.barren.len(), 3);
    let cells = setup.moss.len() * 2;
    assert!((4..=6).contains(&cells));
    advance(&mut game, 60);
    let light = game.grass_observation().unwrap().sunlight.unwrap();
    assert_eq!(light.status, SunStatus::Sampled);
    assert_eq!(light.samples.len(), 6 + cells);
}

#[test]
fn cut_on_one_planet_keeps_a_rooted_fragment_and_the_other_bed() {
    let mut game = ordinary(42);
    game.enable_match_plants();
    let setup = game.match_planting().unwrap();
    let patch = &setup.patches[1];
    let other = physics::planet_entity(setup.patches[0].planet).value();
    let planet = patch.planet;
    let site = Site {
        origin: CellCoord::new(patch.origin[0], patch.origin[1]),
        up: patch.up,
    };
    for ((a, b), (c, d)) in [((0, 1), (0, -2)), ((0, -2), (4, -2)), ((4, -2), (4, 1))] {
        game.world
            .queue_planet_edit(
                planet,
                TerrainEdit {
                    brush: Brush::Capsule {
                        start: site.cell(a, b),
                        end: site.cell(c, d),
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
    }
    advance(&mut game, 60);
    let o = game.grass_observation().unwrap();
    assert!(o.clippings > 0 && o.severed > 0);
    assert!(
        o.tissues
            .iter()
            .filter(|t| t.support == Some(other))
            .count()
            >= 8
    );
    assert!(game.world.terrain_fragments().any(|chunk| {
        o.tissues.iter().any(|t| {
            t.support == Some(chunk.id().value()) && t.role == Role::Root && t.health == 100
        })
    }));
    assert!(o.contacts >= 5);
    assert!(game.terrain_diagnostics().issues.is_empty());
}

#[cfg(feature = "plant-qualification")]
#[test]
fn dense_cut_pairs_use_the_same_ground_and_keep_one_clock() {
    for mode in [None, Some(DirtMode::Round), Some(DirtMode::Angular)] {
        let mut off = ordinary(42);
        if let Some(mode) = mode {
            off.enable_dirt_mode(mode);
        }
        let mut grass = off.clone();
        grass.enable_grass_control(MatchClimate::Varied);
        let mut on = off.clone();
        on.enable_match_plants();
        assert_eq!(
            grass.match_planting().unwrap().patches,
            on.match_planting().unwrap().patches
        );
        assert!(grass.grass_observation().unwrap().moss.is_none());
        let patch = &on.match_planting().unwrap().patches[1];
        assert_eq!(
            (patch.planet, patch.origin, patch.up),
            (0, [36, 2], [0, -1])
        );
        let initial = off.terrain_diagnostics().occupied_cells;
        for state in [&mut off, &mut grass, &mut on] {
            assert!(state.queue_qualification_cut().is_err());
            advance(state, 1800);
            if let Some(o) = state.grass_observation() {
                assert_eq!((o.tick, o.tissues.len()), (30, 42));
            }
            state.queue_qualification_cut().unwrap();
            let mut replay = state.clone();
            for player in [0, 1] {
                let _ = SurfaceSortieScenario::player_frame(state, player);
            }
            SurfaceSortieScenario::step(state, &[], Duration::ZERO);
            assert_eq!(state.terrain_diagnostics().pending_edits, 3);
            advance(state, 120);
            advance(&mut replay, 120);
            assert_eq!(state.grass_observation(), replay.grass_observation());
            let audit = state.terrain_diagnostics();
            assert!(audit.issues.is_empty(), "{:?}", audit.issues);
            assert_eq!(
                initial,
                audit.occupied_cells + audit.loose_cells as u64 + audit.removed_cells
            );
            assert_eq!(audit.pending_edits, 0);
            assert!(audit.removed_cells + audit.loose_cells as u64 > 0);
        }
        assert_eq!(
            off.terrain_diagnostics().occupied_cells,
            on.terrain_diagnostics().occupied_cells
        );
        assert_eq!(
            grass.terrain_diagnostics().motion_hash,
            on.terrain_diagnostics().motion_hash
        );
        assert!(off.grass_profile().is_none() && off.world.grass_damage.is_none());
        let p = on.grass_profile().unwrap();
        assert_eq!((p.steps, p.batches, p.rejected_batches), (1920, 32, 0));
        let o = on.grass_observation().unwrap();
        assert_eq!((o.tick, o.stale_support), (32, 0));
        assert!(o.severed > 0 && o.tissues.len() <= 42);
    }
}

#[test]
fn identical_controls_over_the_same_soil_keep_the_same_flight_and_shot_history() {
    use crate::surface_sortie::combat::SurfaceWeaponAction;

    let mut game = ordinary(7);
    game.enable_dirt_mode(DirtMode::Round);
    game.enable_match_plants();
    // Isolate tissue work. The real Off setting also changes the underlying
    // material, so its bot decisions need not stay in lockstep.
    let mut control = game.clone();
    control.grass = None;
    control.planting = None;
    let mut saw_shell = false;
    let mut saw_laser = false;
    for tick in 0..1200 {
        let mut actions = Vec::new();
        for seat in 0..2 {
            let player = PlayerId::from_index(seat).unwrap();
            actions.push(
                SurfaceSortieAction {
                    primary_held: (10..140).contains(&tick),
                    brake_held: (140..250).contains(&tick),
                    ..Default::default()
                }
                .encode(player),
            );
            actions.push(
                SurfaceWeaponAction {
                    cannon: (21..160).contains(&tick),
                    laser: (60..80).contains(&tick),
                }
                .encode(player),
            );
        }
        for state in [&mut game, &mut control] {
            SurfaceSortieScenario::step(state, &actions, DT);
        }
        saw_shell |= game
            .world
            .debris
            .iter()
            .any(|d| d.kind == DebrisKind::Shell);
        saw_laser |= game.world.ships.iter().any(|s| s.laser_beam.is_some());
        assert_eq!(game.tick(), tick + 1);
        assert_eq!(game.world.ships, control.world.ships);
        assert_eq!(game.world.debris, control.world.debris);
        assert_eq!(game.world.shot_hits, control.world.shot_hits);
        assert_eq!(game.planets(), control.planets());
    }
    assert!(saw_shell && saw_laser);
    assert_eq!(game.grass_observation().unwrap().tick, 20);
    assert_eq!(
        game.terrain_diagnostics().motion_hash,
        control.terrain_diagnostics().motion_hash
    );
}

#[test]
fn a_match_cut_carries_the_soil_pair_on_the_broken_bank() {
    let mut game = ordinary(42);
    game.enable_match_plants();
    let sites = game.match_planting().unwrap().clone();
    let mat = &sites.moss[0];
    assert_eq!(
        (mat.planet, mat.origin, mat.material),
        (0, [39, 1], SOIL.id.0)
    );
    advance(&mut game, 1800);
    let before = game.grass_observation().unwrap();
    // Mirror the qualification cut to free the bank carrying the moss.
    for ((a, b), (c, d)) in [((36, 1), (36, 4)), ((36, 4), (40, 4)), ((40, 4), (40, 1))] {
        game.world
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Capsule {
                        start: CellCoord::new(a, b),
                        end: CellCoord::new(c, d),
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
    }
    advance(&mut game, 1);
    let o = game.grass_observation().unwrap();
    let piece = game.world.terrain_fragments().next().unwrap().id().value();
    for id in &mat.tissues {
        let t = o.tissues.iter().find(|t| t.id == *id).unwrap();
        assert_eq!(t.support, Some(piece));
        assert_eq!(
            t.stores,
            before.tissues.iter().find(|t| t.id == *id).unwrap().stores
        );
    }
    assert!(o.connections.contains(&(mat.tissues[0], mat.tissues[1])));
    assert!(o.severed > 0 && o.detached > 0 && o.tissues.len() == 42);
    advance(&mut game, 59);
    let ledger = game.grass.as_ref().unwrap().plants.observe().ledger;
    for id in &mat.tissues {
        assert_eq!(ledger.surfaces[id].offered, [2, 2, 0]);
    }
    assert!(game.terrain_diagnostics().issues.is_empty());
}

#[test]
fn a_beam_across_a_match_bed_hits_moss_and_grass_without_spending_twice() {
    let mut game = ordinary(42);
    game.enable_match_plants();
    advance(&mut game, 1);
    let before = game.grass_observation().unwrap();
    let id = game.match_planting().unwrap().moss[0].tissues[0];
    let mat = before.tissues.iter().find(|t| t.id == id).unwrap();
    // The two feet can sit at different heights on an interpolated rim.
    // Aim through the center of each soft section.
    let shoot = before
        .tissues
        .iter()
        .find(|t| t.support == mat.support && t.role == Role::Shoot)
        .unwrap();
    let center = mat.pose.position - mat.pose.up * 0.33;
    let direction = (shoot.pose.position - shoot.pose.up * 0.15 - center).normalized();
    let head = center - direction * 0.25;
    damage_tests::pulse(&mut game, head, direction);
    let o = game.grass_observation().unwrap();
    assert!(
        o.tissues
            .iter()
            .any(|t| t.role == Role::Shoot && t.health == 0)
    );
    assert!(o.tissues.iter().any(|t| t.id == id && t.health == 0));
    // Established shoots are size two. Each cushion is size one.
    let dead = o.tissues.iter().filter(|t| t.health == 0);
    assert_eq!(o.damage.failures, dead.clone().count() as u64);
    let size: u16 = dead.map(|t| t.size).sum();
    // A connected group redistributes its finite pool at each failure.
    // Account for the entire group, including the surviving members.
    for (i, lost) in o.damage.loss.into_iter().enumerate() {
        let stores =
            |snapshot: &GrassObservation| snapshot.tissues.iter().map(|t| t.stores[i]).sum::<u64>();
        assert!(lost > 0);
        assert_eq!(stores(&before), stores(&o) + lost);
    }
    assert!(
        (o.damage.laser_work - 0.03 * f64::from(size)).abs() < 1e-6,
        "{:?}, size {size}",
        o.damage
    );
    damage_tests::pulse(&mut game, head, direction);
    assert_eq!(game.grass_observation().unwrap().damage, o.damage);
    for t in before.tissues.iter().filter(|t| t.support != mat.support) {
        assert!(o.tissues.contains(t));
    }
}

#[test]
fn wind_flexes_shoot_tips_but_keeps_their_feet_and_plant_state() {
    let mut game = ordinary(94);
    game.enable_match_plants_with_climate(MatchClimate::Mild);
    let draw = |game: &SurfaceSortieState, tick| {
        let mut frame = RenderFrame::new(SurfaceSortieScenario::player_frame(game, 0).camera);
        game.grass.as_ref().unwrap().draw(
            &mut frame,
            false,
            &game.world,
            &game.atmosphere_field().unwrap(),
            tick,
        );
        frame
    };
    let before = game.grass_observation().unwrap();
    let calm = draw(&game, 0);
    assert_eq!(calm, draw(&game, 20));
    game.enable_seeded_wind(94);
    let windy = draw(&game, 0);
    let primary = game.match_planting().unwrap().patches[0].planet;
    assert_ne!(game.planet_winds()[primary], 0);
    assert_eq!(windy, draw(&game, 0));
    assert_ne!(windy, draw(&game, 20));
    assert_eq!(before, game.grass_observation().unwrap());
    let mut changed = 0;
    for (a, b) in calm.layers[0]
        .primitives
        .iter()
        .zip(&windy.layers[0].primitives)
    {
        if a == b {
            continue;
        }
        let (RenderPrimitive::Polygon(a), RenderPrimitive::Polygon(b)) = (a, b) else {
            panic!("only blades flex")
        };
        assert_eq!(a.points.len(), 5);
        assert_eq!(a.points[0], b.points[0]);
        assert_eq!(a.points[4], b.points[4]);
        assert_ne!(a.points[2], b.points[2]);
        changed += 1;
    }
    assert!(changed > 0);

    // Freeze the animation phase to isolate the passing gust from normal sway.
    game.enable_seeded_storms(94);
    assert_eq!(windy, draw(&game, 0));
    let planet = game.planets()[primary];
    let arm = before.position - planet.position;
    let local = libm::atan2f(arm.y, arm.x) - planet.wrapper_angle;
    assert!((0..300).any(|second| {
        game.world.tick = second * 60;
        game.world
            .local_storm(primary)
            .is_some_and(|s| s.gust_at(local).abs() > 1.)
    }));
    assert_ne!(windy, draw(&game, 0));
    assert_eq!(before.tissues, game.grass_observation().unwrap().tissues);
}

#[test]
fn grass_seed_soaks_and_roots_on_the_rotating_planet() {
    let mut game = ordinary(6);
    game.enable_match_plants_with_climate(MatchClimate::Mild);
    advance(&mut game, 6 * 60);
    let launch = game
        .grass
        .as_ref()
        .unwrap()
        .plants
        .observe()
        .grass_seeds
        .pending
        .unwrap();
    let mut frame = RenderFrame::new(SurfaceSortieScenario::player_frame(&game, 0).camera);
    let bed = game.grass.as_ref().unwrap();
    bed.draw(
        &mut frame,
        false,
        &game.world,
        &game.atmosphere_field().unwrap(),
        game.world.tick,
    );
    let gold = RenderColor::rgb(1., 0.78, 0.15);
    let mut head = false;
    let mut loose = false;
    for primitive in frame.layers.iter().flat_map(|l| &l.primitives) {
        match primitive {
            RenderPrimitive::Polygon(p) if p.fill.is_some_and(|f| f.color == gold) => head = true,
            RenderPrimitive::Circle(c) if c.fill.is_some_and(|f| f.color == gold) => loose = true,
            _ => (),
        }
    }
    assert!(head && loose);
    let mut replay = game.clone();
    for second in 7..=15 {
        let before = game.grass_observation().unwrap();
        advance(&mut game, 60);
        advance(&mut replay, 60);
        let after = game.grass_observation().unwrap();
        assert_eq!(after, replay.grass_observation().unwrap());
        assert!(after.tissues.len() <= before.tissues.len() + 1 && after.tissues.len() <= 42);
        if second == 10 {
            let t = after
                .tissues
                .iter()
                .find(|t| t.parent == Some(launch.parent))
                .unwrap();
            assert_eq!(t.role, Role::Root);
            assert_ne!(t.organism, launch.parent);
            assert_eq!(t.cell, launch.grass.origin);
            assert_eq!(t.support, Some(launch.grass.support.body));
            assert_eq!(t.stores, [18; 3]);
            assert_eq!(after.seed_reserves, [0; 3]);
            assert_eq!(after.seeds_sprouted, 1);
        }
    }
    let o = game.grass_observation().unwrap();
    assert!(
        o.tissues
            .iter()
            .any(|t| t.parent.is_some() && t.role == Role::Shoot)
    );
}

#[test]
fn grass_seed_drift_follows_the_same_wind_as_the_blades() {
    let mut calm = ordinary(6);
    calm.enable_match_plants_with_climate(MatchClimate::Mild);
    advance(&mut calm, 5 * 60);
    let mut windy = calm.clone();
    windy.enable_seeded_wind(6);
    advance(&mut calm, 60);
    advance(&mut windy, 60);
    let launch = |game: &SurfaceSortieState| {
        let bed = game.grass.as_ref().unwrap();
        let o = bed.plants.observe();
        let head = o.grass_seeds.head.unwrap();
        let seed = o.grass_seeds.pending.unwrap();
        let flow = crosswind(
            &game.atmosphere_field().unwrap(),
            Some(seed.grass.support),
            bed.poses[&head.shoot],
        );
        (seed, flow)
    };
    let (base, still) = launch(&calm);
    let (blown, flow) = launch(&windy);
    assert_eq!(still, 0.);
    assert_ne!(flow, 0.);
    assert_eq!(base.from, blown.from);
    assert_eq!(base.parent, blown.parent);
    let [x, y] = base.grass.up;
    let drift = (flow * 3.).round() as i32;
    assert_ne!(drift, 0);
    assert_eq!(
        blown.grass.origin,
        [
            base.grass.origin[0] + y * drift,
            base.grass.origin[1] - x * drift
        ]
    );
}
