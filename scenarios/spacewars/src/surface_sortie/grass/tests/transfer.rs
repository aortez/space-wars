use super::*;

fn index(o: &GrassObservation, id: u64) -> &GrassTissue {
    o.tissues.iter().find(|t| t.id == id).unwrap()
}

fn audit_split(before: &GrassObservation, after: &GrassObservation) {
    assert_eq!(before.tissues.len(), MAX_TISSUES);
    assert_eq!(after.tissues.len(), MAX_TISSUES);
    for old in &before.tissues {
        let t = index(after, old.id);
        assert_eq!(
            (t.stores, t.size, t.health, t.role),
            (old.stores, old.size, old.health, old.role)
        );
    }
    assert_eq!(after.crush_loss, [0; 3]);
    assert_eq!(
        after.connections.len() + after.severed,
        before.connections.len()
    );
    for &(a, b) in &after.connections {
        assert_eq!(index(after, a).support, index(after, b).support);
    }
}

#[test]
fn simultaneous_cut_partitions_a_full_patch_without_changing_physics() {
    let mut state = fixture(7);
    advance(&mut state, 1200);
    let before = state.grass_observation().unwrap();
    state.split_grass_bed().unwrap();
    let mut control = state.clone();
    control.grass = None;
    advance(&mut state, 1);
    advance(&mut control, 1);
    let o = state.grass_observation().unwrap();
    audit_split(&before, &o);
    let body = state.world.terrain_fragments().next().unwrap().id();
    let fragment = state.world.terrain_fragment_motion(body).unwrap();
    assert_eq!(state.world.tick, control.world.tick);
    assert_eq!(Some(fragment), control.world.terrain_fragment_motion(body));
    assert!(fragment.angular_velocity.abs() > 0.);
    for (s, n) in [
        (Some(physics::planet_entity(0).value()), 9),
        (Some(body.value()), 9),
        (None, 3),
    ] {
        assert_eq!(
            o.tissues.iter().filter(|t| t.support == s).count(),
            n,
            "{o:?}"
        );
    }
    assert_eq!(o.contacts, 6);
    assert!(state.terrain_diagnostics().issues.is_empty());
    let mut replay = state.clone();
    for game in [&mut state, &mut replay] {
        advance(game, 59);
    }
    let after = state.grass_observation().unwrap();
    assert_eq!(after, replay.grass_observation().unwrap());
    assert_eq!(after.offered, [96, 96, 0]);
    assert_eq!(after.contacts, 6);
    assert!(
        after
            .tissues
            .iter()
            .any(|t| t.support == Some(body.value()) && t.health == 100)
    );
}

#[test]
fn a_clipping_uses_its_stores_and_expires_without_consuming_the_ground() {
    let mut state = noon();
    advance(&mut state, 1200);
    state.split_grass_bed().unwrap();
    advance(&mut state, 1);
    let after = state.grass_observation().unwrap();
    let loose: Vec<_> = after
        .tissues
        .iter()
        .filter(|t| t.support.is_none())
        .map(|t| t.id)
        .collect();
    assert!(!loose.is_empty());
    let hash = state.planet_terrain(0).unwrap().hash();
    advance(&mut state, 100 * 60);
    let o = state.grass_observation().unwrap();
    for &id in &loose {
        let t = index(&o, id);
        assert_eq!(t.support, None);
        assert!(
            t.health > 0 && t.health < 100 && t.shortage_seconds > 60,
            "{t:?}"
        );
    }
    assert!(o.landed > 0);
    advance(&mut state, 100 * 60);
    let o = state.grass_observation().unwrap();
    assert!(o.tissues.iter().all(|t| !loose.contains(&t.id)));
    assert!(o.retired >= loose.len());
    assert_eq!(o.clippings, 0);
    assert_eq!(hash, state.planet_terrain(0).unwrap().hash());
    assert_eq!(state.world.terrain_fragments().count(), 1);
    assert!(o.contacts >= 6);
    let piece = state.world.terrain_fragments().next().unwrap().id().value();
    assert!(
        o.tissues
            .iter()
            .filter(|t| t.support == Some(piece))
            .all(|t| t.health == 100)
    );
    assert!(
        o.tissues
            .iter()
            .any(|t| t.support == Some(piece) && t.role == Role::Shoot)
    );
}

#[test]
fn deposited_root_keeps_its_identity_in_both_grain_modes() {
    for mode in [DirtMode::Round, DirtMode::Angular] {
        let mut state = noon();
        state.enable_dirt_mode(mode);
        advance(&mut state, 1200);
        let before = state.grass_observation().unwrap();
        let root = before
            .tissues
            .iter()
            .find(|t| t.role == Role::Root && t.cell != before.origin)
            .unwrap();
        let c = CellCoord::new(root.cell[0], root.cell[1]);
        let local = state.planet_terrain(0).unwrap().cell_center(c);
        for cycle in 1..=2 {
            state.world.queue_fixture_release(0, local, 0).unwrap();
            advance(&mut state, 1);
            let grain = state
                .world
                .loose_terrain()
                .unwrap()
                .iter()
                .next()
                .unwrap()
                .id();
            let o = state.grass_observation().unwrap();
            assert_eq!(index(&o, root.id).support, Some(grain.value()));
            assert_eq!(index(&o, root.id).cell, [0, 0]);
            assert_eq!(o.contacts, 7);
            advance(&mut state, 119);
            let o = state.grass_observation().unwrap();
            assert_eq!(
                state.world.loose_terrain().unwrap().deposited_cells(),
                cycle,
                "{mode:?}"
            );
            assert_eq!(index(&o, root.id).support, root.support);
            assert_eq!(index(&o, root.id).cell, root.cell);
            assert_eq!(o.contacts, 7);
            assert_eq!(o.offered, [112, 112, 0]);
            assert!(state.terrain_diagnostics().issues.is_empty());
        }
    }
}

fn remove(state: &mut SurfaceSortieState, body: PhysicsId, cell: CellCoord) {
    state
        .world
        .queue_material_edit(
            body,
            TerrainEdit {
                brush: Brush::Circle {
                    center: cell,
                    radius: 0,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
}

#[test]
fn a_clipping_that_lands_on_fertile_dirt_does_not_plant_itself() {
    let mut state = noon();
    advance(&mut state, 60);
    let before = state.grass_observation().unwrap();
    let c = origin(&state);
    remove(&mut state, physics::planet_entity(0), c);
    advance(&mut state, 60);
    let o = state.grass_observation().unwrap();
    assert_eq!((o.landed, o.clippings, o.contacts), (1, 1, 0));
    assert_eq!(o.offered, [0; 3]);
    assert!(o.tissues.iter().all(|t| t.support.is_none()));
    let p = o.tissues[0].pose.position;
    assert!(p.distance_to(before.position) > 0.4);
    let r = uptake(&state.world, [1000; 2]).unwrap();
    let point = r
        .world
        .world_point_to_body(r.assembly.body(), p - o.up * 0.05)
        .unwrap();
    let dirt = r.geometry.source_cell(r.terrain, point).unwrap();
    assert_eq!(r.soil([dirt.x, dirt.y]), Some([1000; 2]));
    let hash = r.terrain.hash();
    advance(&mut state, 200 * 60);
    let o = state.grass_observation().unwrap();
    assert_eq!(o.retired, 2);
    assert!(o.tissues.is_empty() && o.clippings == 0 && o.contacts == 0);
    assert_eq!(state.planet_terrain(0).unwrap().hash(), hash);
    assert_eq!(fixture(7).grass_observation().unwrap().retired, 0);
}

#[test]
fn fresh_growth_after_a_crushed_shoot_is_paid_for_and_gets_a_new_identity() {
    let mut state = noon();
    advance(&mut state, 1200);
    let o = state.grass_observation().unwrap();
    let blade = o.tissues.iter().find(|t| t.role == Role::Shoot).unwrap();
    let c = CellCoord::new(blade.cell[0], blade.cell[1]);
    let f = &mut state.world.terrain.planets.get_mut(&0).unwrap().field;
    f.deposit_cells(&[CellDeposit {
        cell: Cell {
            material: ROCK,
            durability: 100,
        },
        coordinate: c,
        cell_size: f.cell_size(),
    }])
    .unwrap();
    terrain::refresh_planet_terrain(&mut state.world, 0);
    advance(&mut state, 1);
    let cut = state.grass_observation().unwrap();
    assert_eq!(cut.crushed, 1);
    assert_eq!(cut.crush_loss, blade.stores);
    assert_eq!(cut.tissues.len(), MAX_TISSUES - 1);
    remove(&mut state, physics::planet_entity(0), c);
    advance(&mut state, 59);
    let grown = state.grass_observation().unwrap();
    let replacement = grown.tissues.iter().find(|t| t.cell == blade.cell).unwrap();
    assert!(replacement.id > blade.id && replacement.role == Role::Shoot);
    assert_eq!(grown.growth, [4; 3]);
    assert_eq!(grown.crush_loss, blade.stores);
}

#[test]
fn an_occupied_destination_leaves_the_root_on_its_grain_until_clear() {
    for mode in [DirtMode::Round, DirtMode::Angular] {
        let mut game = noon();
        game.enable_dirt_mode(mode);
        advance(&mut game, 1200);
        let o = game.grass_observation().unwrap();
        let root = o
            .tissues
            .iter()
            .find(|t| t.role == Role::Root && t.cell != o.origin)
            .unwrap();
        let c = CellCoord::new(root.cell[0], root.cell[1]);
        let local = game.planet_terrain(0).unwrap().cell_center(c);
        game.world.queue_fixture_release(0, local, 0).unwrap();
        advance(&mut game, 1);
        // The corner is inside the candidate square but clear of both grain shapes.
        block(
            &mut game.world,
            90191,
            root.pose.position + Vec2::splat(0.425),
            0.035,
        );
        advance(&mut game, 120);
        let loose = game.world.loose_terrain().unwrap();
        assert_eq!(loose.deposited_cells(), 0);
        assert_eq!(
            index(&game.grass_observation().unwrap(), root.id).support,
            Some(loose.iter().next().unwrap().id().value())
        );
        assert_eq!(game.planet_terrain(0).unwrap().cell(c), Some(Cell::VOID));
        assert!(
            game.world
                .physics
                .world
                .remove_entity(PhysicsId::new(90191))
        );
        advance(&mut game, 120);
        assert_eq!(game.world.loose_terrain().unwrap().deposited_cells(), 1);
        assert_eq!(
            index(&game.grass_observation().unwrap(), root.id).support,
            root.support
        );
    }
}

#[test]
fn cropping_a_fragment_again_and_destroying_it_cannot_restore_planet_supply() {
    let mut state = noon();
    advance(&mut state, 1200);
    state.split_grass_bed().unwrap();
    advance(&mut state, 1);
    let o = state.grass_observation().unwrap();
    let piece = state.world.terrain_fragments().next().unwrap();
    let first = piece.id();
    let w = piece.terrain.width();
    let h = piece.terrain.height();
    assert_eq!((w.min(h), w.max(h)), (2, 3));
    for i in 0..2 {
        remove(
            &mut state,
            first,
            if w == 3 {
                CellCoord::new(1, i)
            } else {
                CellCoord::new(i, 1)
            },
        );
    }
    advance(&mut state, 1);
    let cut = state.grass_observation().unwrap();
    assert_eq!(cut.contacts, 5);
    let pieces: Vec<_> = state.world.terrain_fragments().map(|f| f.id()).collect();
    assert_eq!(pieces.len(), 2);
    for id in pieces {
        let root = cut
            .tissues
            .iter()
            .find(|t| t.role == Role::Root && t.support == Some(id.value()))
            .unwrap();
        assert_eq!(index(&o, root.id).support, Some(first.value()));
        let c = CellCoord::new(root.cell[0], root.cell[1]);
        remove(&mut state, id, c);
    }
    advance(&mut state, 58);
    let lost = state.grass_observation().unwrap();
    assert_eq!(lost.contacts, 3);
    assert_eq!(lost.offered, [48, 48, 0]);
    assert!(
        lost.tissues
            .iter()
            .all(|t| t.support.is_none() || t.support == Some(physics::planet_entity(0).value()))
    );
    assert!(state.world.terrain.mined_ore_sites.is_empty());
    assert!(state.terrain_diagnostics().issues.is_empty());
}

#[test]
fn release_preserves_the_spinning_surface_pose_and_point_velocity_before_the_solve() {
    let mut state = fixture(7);
    advance(&mut state, 1200);
    let before = state.grass_observation().unwrap();
    state.split_grass_bed().unwrap();
    let bed = state.grass.as_mut().unwrap();
    let planet = state.world.physics.planet_body(0);
    let original_center = state.world.physics.world.center_of_mass(planet).unwrap();
    let tracked = bed.track(&mut state.world);
    terrain::commit(&mut state.world);
    bed.reconcile(&mut state.world, tracked, None);
    bed.refresh_poses(&state.world);
    let shift = state.world.physics.world.center_of_mass(planet).unwrap() - original_center;
    assert!(shift.length() > 0.01);
    let cut = state.grass_observation().unwrap();
    for old in &before.tissues {
        let current = index(&cut, old.id);
        let pose = current.pose;
        assert!(pose.position.distance_to(old.pose.position) < 0.0001);
        // Rapier keeps the position-driven planet's solved COM velocity
        // until the next step. Only its retained bank has a new lever arm.
        // A released fragment or clipping inherits the old point velocity.
        let expected = if current.support == Some(planet.entity.value()) {
            old.pose.velocity - Vec2::new(-shift.y, shift.x) * old.pose.spin
        } else {
            old.pose.velocity
        };
        assert!(
            pose.velocity.distance_to(expected) < 0.0001,
            "{current:?} expected {expected:?}, before {:?}, shift {shift:?}",
            old.pose
        );
        assert!((pose.spin - old.pose.spin).abs() < 0.0001);
        assert!(pose.up.distance_to(old.pose.up) < 0.0001);
    }
    assert_eq!(cut.tick, before.tick);
}

#[test]
fn sunlight_tracks_the_tumbling_fragment_independently_of_views() {
    let mut game = fixture(7);
    advance(&mut game, 1200);
    game.split_grass_bed().unwrap();
    advance(&mut game, 1);
    let piece = game.world.terrain_fragments().next().unwrap().id().value();
    let start = game.grass_observation().unwrap();
    let shoot = start
        .tissues
        .iter()
        .find(|t| t.role == Role::Shoot && t.support == Some(piece))
        .unwrap();
    let mut unseen = game.clone();
    for second in 21..=25 {
        let remaining = second * 60 - game.tick();
        advance(&mut game, remaining as usize - 1);
        let old = game.grass_observation().unwrap().sunlight.unwrap();
        assert_eq!(game.tick() - old.step, 59);
        let _ = SurfaceSortieScenario::player_frame(&game, 0);
        advance(&mut game, 1);
        advance(&mut unseen, remaining as usize);
        let o = game.grass_observation().unwrap();
        assert_eq!(Some(&o), unseen.grass_observation().as_ref());
        let t = index(&o, shoot.id);
        assert_eq!(t.support, Some(piece));
        assert_ne!(t.pose.up, shoot.pose.up);
        let light = o.sunlight.as_ref().unwrap();
        assert_eq!(
            (light.status, light.step),
            (SunStatus::Sampled, second * 60)
        );
        let sample = light.samples.iter().find(|s| s.tissue == t.id).unwrap();
        let to_sun = light.sun.unwrap() - t.pose.position;
        assert!((sample.direction - to_sun / to_sun.length()).length() < 1e-5);
        assert!(sample.origin.distance_to(t.pose.position) < 1.);
        assert!(o.contacts >= 6 && o.stale_support == 0);
    }
}

#[test]
fn complete_excavation_exhausts_every_clipping_without_replanting() {
    let mut game = fixture(7);
    advance(&mut game, 1200);
    let before = game.grass_observation().unwrap();
    let site = Site {
        origin: origin(&game),
        up: game.grass.as_ref().unwrap().primary().up,
    };
    let initial = game.terrain_diagnostics().occupied_cells;
    for row in [-1, 0] {
        game.world
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Capsule {
                        start: site.cell(-HALF_WIDTH, row),
                        end: site.cell(HALF_WIDTH, row),
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
    }
    advance(&mut game, 1);
    let free = game.grass_observation().unwrap();
    audit_split(&before, &free);
    assert!(free.tissues.iter().all(|t| t.support.is_none()));
    let surviving = game.planet_terrain(0).unwrap().hash();
    for _ in 0..4 {
        advance(&mut game, 60 * 60);
        let o = game.grass_observation().unwrap();
        assert_eq!((o.contacts, o.offered, o.growth), (0, [0; 3], [0; 3]));
        assert_eq!(o.retired + o.tissues.len(), before.tissues.len());
        assert!(o.tissues.iter().all(|t| t.support.is_none()));
        assert_eq!(game.planet_terrain(0).unwrap().hash(), surviving);
    }
    let end = game.grass_observation().unwrap();
    assert_eq!(
        (end.retired, end.clippings, end.stale_support),
        (MAX_TISSUES, 0, 0)
    );
    assert!(end.connections.is_empty() && end.sunlight.unwrap().samples.is_empty());
    let audit = game.terrain_diagnostics();
    assert!(audit.issues.is_empty());
    assert_eq!(initial, audit.occupied_cells + audit.removed_cells);
}
