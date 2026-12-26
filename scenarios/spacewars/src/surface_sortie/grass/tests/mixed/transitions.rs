use super::*;

fn offered(game: &SurfaceSortieState, id: u64) -> plants::Resources {
    let bed = game.grass.as_ref().unwrap();
    bed.plants.observe().ledger.surfaces[&id].offered
}

fn release_soil(mode: DirtMode) -> (SurfaceSortieState, GrassObservation, PhysicsBodyId) {
    let mut game = steady();
    game.enable_dirt_mode(mode);
    let before = game.grass_observation().unwrap();
    let [x, y] = surface(&before, 2).source;
    let field = game.planet_terrain(0).unwrap();
    let local = field.cell_center(CellCoord::new(x, y));
    game.world.queue_fixture_release(0, local, 0).unwrap();
    advance(&mut game, 1);
    let pool = game.world.loose_terrain().unwrap();
    let body = pool.iter().next().unwrap().body();
    (game, before, body)
}

#[test]
fn releasing_and_repacking_each_material_preserves_the_tissue_and_severs_the_link() {
    for mode in [DirtMode::Round, DirtMode::Angular] {
        for id in [2, 4, 6] {
            let mut game = steady();
            game.enable_dirt_mode(mode);
            let old = game.grass_observation().unwrap();
            let source = surface(&old, id);
            let [x, y] = source.source;
            let coord = CellCoord::new(x, y);
            let field = game.planet_terrain(0).unwrap();
            let cell = field.cell(coord).unwrap();
            let p = field.cell_center(coord);
            game.world.queue_fixture_release(0, p, 0).unwrap();
            SurfaceSortieScenario::step(&mut game, &[], Duration::ZERO);
            assert_eq!(game.grass_observation().unwrap(), old);
            let mut replay = game.clone();
            advance(&mut game, 1);
            let o = game.grass_observation().unwrap();
            let t = tissue(&o, id);
            let grain = game.world.loose_terrain().unwrap().iter().next().unwrap();
            assert_eq!(grain.cell(), cell);
            assert_eq!(t.support, Some(grain.id().value()));
            assert_eq!(surface(&o, id).source, [0, 0]);
            assert_eq!((t.health, t.stores), (100, [12; 3]));
            assert_eq!(tissue(&o, id + 1).stores, [12; 3]);
            assert!(!o.connections.contains(&(id, id + 1)));
            let physics = &game.world.physics.world;
            assert_eq!(
                t.pose.velocity,
                physics
                    .velocity_at_point(grain.body(), t.pose.position)
                    .unwrap()
            );
            assert!(t.pose.position.distance_to(tissue(&old, id).pose.position) < 0.02);
            let bed = game.grass.as_ref().unwrap();
            let samples = bed.plants.observe();
            let current = samples.tissues.iter().find(|t| t.id == id).unwrap();
            assert!(
                exposure(&game.world, current, bed.availability, bed.moss.as_deref())
                    .surface_contact
            );
            advance(&mut game, 119);
            advance(&mut replay, 120);
            let after = game.grass_observation().unwrap();
            assert_eq!(game.grass_observation(), replay.grass_observation());
            assert_eq!(
                game.world.loose_terrain().unwrap().deposited_cells(),
                1,
                "{mode:?} {id}"
            );
            assert_eq!(game.planet_terrain(0).unwrap().cell(coord), Some(cell));
            assert_eq!(tissue(&after, id).support, tissue(&old, id).support);
            assert_eq!(surface(&after, id), source);
            assert!(!after.connections.contains(&(id, id + 1)));
            assert_eq!(offered(&game, id), [2, 2, 0]);
            assert!(game.terrain_diagnostics().issues.is_empty());
        }
    }
}

#[test]
fn a_cut_opens_a_paid_path_down_the_crater_but_no_remote_patch() {
    let mut game = steady();
    remove(&mut game, [56, 119]);
    remove(&mut game, [60, 1]);
    advance(&mut game, 1);
    let first = game.grass_observation().unwrap();
    assert_eq!(first.moss.as_ref().unwrap().surfaces.len(), 6);
    let mut previous = first;
    let mut reached = None;
    for second in 1..=30 {
        advance(&mut game, 60);
        let o = game.grass_observation().unwrap();
        for t in o.tissues.iter().filter(|t| t.role == Role::Moss) {
            assert!(t.cell[1] > 5);
            if previous.tissues.iter().any(|p| p.id == t.id) {
                continue;
            }
            let parent = o.connections.iter().find(|(_, b)| *b == t.id).unwrap().0;
            let p = tissue(&previous, parent);
            assert_eq!(p.support, t.support);
            assert_eq!(
                p.cell[0].abs_diff(t.cell[0]) + p.cell[1].abs_diff(t.cell[1]),
                1
            );
            assert_eq!(o.growth, [20; 3]);
            if t.cell == [56, 119] {
                assert!(reached.replace(second).is_none());
            }
        }
        previous = o;
    }
    assert_eq!(reached, Some(13));
}

#[test]
fn a_detached_mat_lands_without_uptake_and_retires_without_removing_terrain() {
    let mut game = steady();
    let before = game.grass_observation().unwrap();
    for id in [2, 3] {
        remove(&mut game, surface(&before, id).source);
    }
    advance(&mut game, 1);
    let o = game.grass_observation().unwrap();
    assert_eq!((o.clippings, o.detached), (1, 2));
    let hash = game.planet_terrain(0).unwrap().hash();
    advance(&mut game, 59);
    let landed = game.grass_observation().unwrap();
    assert_eq!(landed.landed, 1);
    let ledger = game.grass.as_ref().unwrap().plants.observe().ledger;
    for id in [2, 3] {
        assert_eq!(tissue(&landed, id).support, None);
        assert_eq!(ledger.surfaces[&id].offered, [0; 3]);
    }
    advance(&mut game, 100 * 60);
    let o = game.grass_observation().unwrap();
    assert!(tissue(&o, 2).shortage_seconds > 60 && tissue(&o, 2).health < 100);
    advance(&mut game, 100 * 60);
    let after = game.grass_observation().unwrap();
    assert_eq!(after.clippings, 0);
    assert!(after.tissues.iter().all(|t| ![2, 3].contains(&t.id)));
    assert_eq!(game.planet_terrain(0).unwrap().hash(), hash);
}

#[test]
fn burial_keeps_the_original_attachment_until_reveal_or_death() {
    let mut game = steady();
    advance(&mut game, 60);
    let before = game.grass_observation().unwrap();
    cover(&mut game, 2);
    advance(&mut game, 65 * 60);
    let o = game.grass_observation().unwrap();
    assert!(surface(&o, 2).buried);
    assert_eq!(surface(&o, 2).source, surface(&before, 2).source);
    assert_eq!(tissue(&o, 2).cell, tissue(&before, 2).cell);
    assert_eq!(o.damage.crush_work, 0.);
    assert_eq!(o.sunlight.as_ref().unwrap().intensity(2), 0);
    assert_eq!(
        (tissue(&o, 2).shade_seconds, tissue(&o, 2).health),
        (65, 95)
    );
    assert!(
        !game
            .grass
            .as_ref()
            .unwrap()
            .plants
            .observe()
            .ledger
            .surfaces[&2]
            .eligible
    );
    let mut sustained = game.clone();
    remove(&mut game, tissue(&before, 2).cell);
    advance(&mut game, 60);
    let revealed = game.grass_observation().unwrap();
    assert_eq!(surface(&revealed, 2), surface(&before, 2));
    assert_eq!(
        (
            tissue(&revealed, 2).shade_seconds,
            tissue(&revealed, 2).health
        ),
        (0, 100)
    );
    advance(&mut sustained, 95 * 60);
    assert_eq!(tissue(&sustained.grass_observation().unwrap(), 2).health, 0);
    remove(&mut sustained, tissue(&before, 2).cell);
    advance(&mut sustained, 60);
    assert_eq!(tissue(&sustained.grass_observation().unwrap(), 2).health, 0);
}

#[test]
fn identical_rebuild_preserves_moss_but_a_stale_handle_cannot_claim_a_new_field() {
    let mut game = steady();
    advance(&mut game, 60);
    let before = game.grass_observation().unwrap();
    let same = game.planet_terrain(0).unwrap().clone();
    game.world.install_planet_field(0, same.clone()).unwrap();
    game.world.install_planet_field(0, same).unwrap();
    advance(&mut game, 1);
    let after = game.grass_observation().unwrap();
    for s in &before.moss.as_ref().unwrap().surfaces {
        assert_eq!(surface(&after, s.tissue), s);
        assert_eq!(
            tissue(&after, s.tissue).stores,
            tissue(&before, s.tissue).stores
        );
    }
    let new = terrain::generate_field(SURFACE_RADIUS, 9).unwrap();
    game.world.install_planet_field(0, new).unwrap();
    advance(&mut game, 59);
    let stale = game.grass_observation().unwrap();
    assert!(stale.moss.as_ref().unwrap().surfaces.is_empty());
    assert_eq!(stale.moss.unwrap().offered, [0; 3]);
}

#[test]
fn a_spinning_crop_supports_paid_growth_across_its_trimmed_air_border() {
    let mut game = mixed(8);
    advance(&mut game, 59);
    game.split_grass_bed().unwrap();
    let mut replay = game.clone();
    advance(&mut game, 1);
    advance(&mut replay, 1);
    let o = game.grass_observation().unwrap();
    assert_eq!(replay.grass_observation().unwrap(), o);
    let piece = game.world.terrain_fragments().next().unwrap();
    let key = piece.id().value();
    let t = tissue(&o, 2);
    assert_eq!(t.support, Some(key));
    assert!(t.pose.spin.abs() > 0.);
    let buds: Vec<_> = o
        .tissues
        .iter()
        .filter(|t| t.role == Role::Moss && t.support == Some(key))
        .collect();
    assert_eq!(buds.len(), 3);
    assert_eq!(o.growth, [20; 3]);
    let child = buds.last().unwrap();
    assert!(
        piece
            .terrain
            .cell(CellCoord::new(child.cell[0], child.cell[1]))
            .is_none()
    );
    assert!(
        o.connections
            .iter()
            .any(|(a, b)| *b == child.id && [2, 3].contains(a))
    );
    let spin = t.pose.up;
    advance(&mut game, 60);
    let o = game.grass_observation().unwrap();
    assert!(tissue(&o, 2).pose.up.dot(spin) < 1.);
    assert_eq!(tissue(&o, child.id).support, Some(key));
    assert_eq!(offered(&game, child.id), [2, 2, 0]);
}

#[test]
fn a_full_mat_can_split_at_every_surface_without_extra_plant_slots() {
    let mut game = mixed(7);
    advance(&mut game, 126 * 60);
    let before = game.grass_observation().unwrap();
    let m = before.moss.as_ref().unwrap();
    assert_eq!(m.surfaces.len(), 21);
    for source in m.surfaces.iter().map(|s| s.source).collect::<BTreeSet<_>>() {
        remove(&mut game, source);
    }
    let mut plain = super::super::damage_tests::bare(&game);
    advance(&mut game, 1);
    advance(&mut plain, 1);
    assert_eq!(
        game.terrain_diagnostics().motion_hash,
        plain.terrain_diagnostics().motion_hash
    );
    let o = game.grass_observation().unwrap();
    assert_eq!(o.tissues.len(), before.tissues.len());
    assert!(o.moss.as_ref().unwrap().surfaces.is_empty());
    for s in &m.surfaces {
        let t = tissue(&o, s.tissue);
        assert_eq!(t.support, None);
        assert_eq!(t.stores, tissue(&before, t.id).stores);
    }
    assert!(o.clippings > 0 && o.clippings <= 42);
}

#[test]
fn a_tumbling_grain_takes_supply_and_light_at_its_current_position() {
    for mode in [DirtMode::Round, DirtMode::Angular] {
        let (mut game, old, body) = release_soil(mode);
        let up = tissue(&old, 2).pose.up;
        assert!(
            game.world
                .physics
                .world
                .set_velocity(body, up * 30., 1., true)
        );
        advance(&mut game, 59);
        let o = game.grass_observation().unwrap();
        let t = tissue(&o, 2);
        assert_eq!(t.support, Some(body.entity.value()));
        assert!(t.pose.up.dot(up) < 0.8);
        assert!((t.pose.position - tissue(&old, 2).pose.position).dot(up) > 10.);
        let ray = o
            .sunlight
            .as_ref()
            .unwrap()
            .samples
            .iter()
            .find(|s| s.tissue == 2)
            .unwrap();
        assert_eq!(ray.origin, t.pose.position);
        assert_eq!(offered(&game, 2), [2, 2, 0]);
    }
}

#[test]
fn a_turned_grain_cannot_move_a_resident_or_choose_a_different_face() {
    let (game, before, body) = release_soil(DirtMode::Round);
    let [x, y] = surface(&before, 2).source;
    let pose = game.world.physics.world.motion(body).unwrap();
    for (turn, occupied) in [
        (-std::f32::consts::FRAC_PI_4, true),
        (std::f32::consts::PI, false),
    ] {
        let mut settled = game.clone();
        assert!(
            settled
                .world
                .physics
                .world
                .set_pose(body, pose.position, pose.angle + turn, true)
        );
        advance(&mut settled, 119);
        assert_eq!(settled.world.loose_terrain().unwrap().deposited_cells(), 1);
        let o = settled.grass_observation().unwrap();
        assert_eq!(surface(&o, 3), surface(&before, 3));
        assert_eq!(tissue(&o, 3).cell, tissue(&before, 3).cell);
        if occupied {
            assert!(tissue(&o, 2).support.is_none());
        } else {
            assert_eq!(surface(&o, 2).source, [x, y]);
            assert!(surface(&o, 2).buried);
            assert_eq!(tissue(&o, 2).cell, [x, y - 1]);
        }
    }
}
