//! Ordinary two-seat matches. Removing the founding cell on the first
//! terrain boundary leaves the patch and the clipping in relative motion.
//! No velocity, rest point, growth timer or attachment is injected.
use super::*;

fn planted() -> SurfaceSortieState {
    let mut game = SurfaceSortieScenario::init_material_match(42);
    game.enable_seeded_atmospheres(42);
    game.enable_seeded_planet_water(42);
    game.enable_match_plants_with_climate(MatchClimate::Mild);
    game
}

fn cut(game: &mut SurfaceSortieState, x: i32, y: i32) {
    game.world
        .queue_planet_edit(
            2,
            TerrainEdit {
                brush: Brush::Circle {
                    center: CellCoord::new(x, y),
                    radius: 0,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
}

pub(in crate::surface_sortie::grass) fn falling() -> SurfaceSortieState {
    let mut game = planted();
    cut(&mut game, 92, 2);
    game
}

fn tissue(o: &GrassObservation, id: u64) -> &GrassTissue {
    o.tissues.iter().find(|t| t.id == id).unwrap()
}

fn stores(o: &GrassObservation) -> plants::Resources {
    std::array::from_fn(|i| o.tissues.iter().map(|t| t.stores[i]).sum())
}

fn advance_to(game: &mut SurfaceSortieState, tick: usize) {
    advance(game, tick - game.tick() as usize);
}

#[test]
fn one_rotating_contact_one_partial_offer_one_paid_root() {
    let mut game = falling();
    let mut bare = damage_tests::bare(&game);
    let initial = game.grass_observation().unwrap();
    let before = tissue(&initial, 1);
    assert_eq!(before.cell, [92, 2]);
    game.grass.as_mut().unwrap().plants.damage(1, 58).unwrap();
    advance_to(&mut game, 60);
    let o = game.grass_observation().unwrap();
    assert_eq!((o.clippings, o.recovered), (1, 0));
    assert_eq!(tissue(&o, 1).support, None);
    let roots = |s: &SurfaceSortieState| s.grass.as_ref().unwrap().plants.observe().ledger.roots;
    assert_eq!(roots(&game)[&1].offered, [0; 3]);

    advance_to(&mut game, 105);
    let settling = game.grass_observation().unwrap();
    let a = &settling.rooting[0];
    assert_eq!(
        (a.tissue, a.cell, a.settled_ms, a.growth_ms),
        (1, [89, 2], 250, 0)
    );
    let p = game
        .grass
        .as_ref()
        .unwrap()
        .recovery
        .as_ref()
        .unwrap()
        .points[&1];
    assert!(p.relative_speed < 0.001 && tissue(&settling, 1).pose.velocity.length() > 1.);
    let mut replay = game.clone();
    for seat in [0, 1, 1, 0] {
        let _ = SurfaceSortieScenario::player_frame(&game, seat);
        SurfaceSortieScenario::step(&mut game, &[], Duration::ZERO);
        assert_eq!(game.grass_observation().unwrap(), settling);
    }
    advance_to(&mut game, 120);
    assert_eq!(roots(&game)[&1].offered[0], 8);
    assert!((1..8).contains(&roots(&game)[&1].offered[1]));
    advance_to(&mut game, 165);
    let growing = game.grass_observation().unwrap();
    assert_eq!(
        (growing.rooting[0].settled_ms, growing.rooting[0].growth_ms),
        (500, 750)
    );
    assert_eq!(tissue(&growing, 1).support, None);
    advance_to(&mut game, 179);
    let loose = game.grass_observation().unwrap();
    let old = tissue(&loose, 1).pose;
    let predicted = old.position + old.velocity * DT.as_secs_f32();
    let hash = game.planet_terrain(2).unwrap().hash();
    advance(&mut game, 1);
    let o = game.grass_observation().unwrap();
    assert_eq!((o.recovered, o.clippings, o.landed), (1, 0, 0));
    assert!(o.rooting.is_empty());
    assert_eq!(o.tissues.len(), loose.tissues.len() + 1);
    assert_eq!(o.growth, [6; 3]);
    let root = tissue(&o, 1);
    assert_eq!(
        (root.organism, root.health, root.support, root.cell),
        (
            before.organism,
            42 + 3 * plants::grass::physiology().recovery_per_tick,
            before.support,
            [89, 2]
        )
    );
    assert_eq!(tissue(&o, 2).support, root.support);
    assert!(root.pose.position.distance_to(predicted) < 0.01);
    assert!(root.pose.velocity.distance_to(old.velocity) < 0.2);
    let tip = o
        .tissues
        .iter()
        .find(|t| t.cell == [89, 3] && t.support == root.support)
        .unwrap();
    assert_eq!(
        (tip.role, tip.size, tip.organism),
        (Role::Root, 2, before.organism)
    );
    assert!(o.connections.contains(&(1, tip.id)));
    assert!(!roots(&game).contains_key(&tip.id));
    assert_eq!(hash, game.planet_terrain(2).unwrap().hash());
    let ledger = game.grass.as_ref().unwrap().plants.observe().ledger;
    assert_eq!(ledger.results, [Ok(())]);
    for i in 0..3 {
        assert_eq!(
            stores(&loose)[i] + ledger.intake[i],
            stores(&o)[i] + ledger.maintenance[i] + ledger.growth[i] + ledger.loss[i]
        );
    }
    advance_to(&mut replay, 180);
    assert_eq!(replay.grass_observation().unwrap(), o);
    advance_to(&mut bare, 180);
    assert_eq!(
        bare.terrain_diagnostics().motion_hash,
        game.terrain_diagnostics().motion_hash
    );
    assert_eq!(bare.planets(), game.planets());
    assert_eq!(game.claim_observation(2, 0), bare.claim_observation(2, 0));
    advance_to(&mut game, 240);
    assert!(roots(&game)[&tip.id].eligible);
    assert_eq!(game.grass_observation().unwrap().recovered, 1);
    assert_eq!(planted().grass_observation().unwrap(), initial);
}

#[test]
fn cropping_the_same_soil_during_growth_preserves_time_and_commits_on_the_moving_piece() {
    let mut game = falling();
    advance_to(&mut game, 155);
    let before = game.grass_observation().unwrap();
    assert!(before.rooting[0].growth_ms > 500);
    for ((a, b), (c, d)) in [((87, 1), (87, 4)), ((87, 4), (91, 4)), ((91, 4), (91, 1))] {
        game.world
            .queue_planet_edit(
                2,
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
    let mut bare = damage_tests::bare(&game);
    advance(&mut game, 1);
    let mid = game.grass_observation().unwrap();
    let a = &mid.rooting[0];
    assert_ne!(a.support, before.rooting[0].support);
    assert_eq!((a.cell, a.settled_ms, a.growth_ms), ([2, 1], 500, 600));
    let mut replay = game.clone();
    for g in [&mut game, &mut replay, &mut bare] {
        advance_to(g, 180);
    }
    let o = game.grass_observation().unwrap();
    assert_eq!(o, replay.grass_observation().unwrap());
    assert_eq!(o.recovered, 1);
    for id in [1, 2] {
        assert_eq!(tissue(&o, id).support, Some(a.support));
    }
    let f = PhysicsId::new(a.support);
    let motion = game.world.terrain_fragment_motion(f).unwrap();
    assert!(motion.linear_velocity.length() > 1.);
    assert_eq!(Some(motion), bare.world.terrain_fragment_motion(f));
    assert_eq!(o.growth, [6; 3]);
    assert!(game.terrain_diagnostics().issues.is_empty());
}

#[test]
fn mining_either_cell_resets_work_and_a_real_deposit_must_settle_again() {
    for mode in [DirtMode::Round, DirtMode::Angular] {
        for y in [2, 3] {
            let mut game = planted();
            game.enable_dirt_mode(mode);
            cut(&mut game, 92, 2);
            advance_to(&mut game, 125);
            assert!(game.grass_observation().unwrap().rooting[0].growth_ms > 0);
            let local = game
                .planet_terrain(2)
                .unwrap()
                .cell_center(CellCoord::new(89, y));
            game.world.queue_fixture_release(2, local, 0).unwrap();
            advance(&mut game, 1);
            let o = game.grass_observation().unwrap();
            assert!(
                o.rooting
                    .iter()
                    .all(|a| a.settled_ms == 0 && a.growth_ms == 0)
            );
            assert_eq!(tissue(&o, 1).support, None);
            advance_to(&mut game, 180);
            assert_eq!(game.world.loose_terrain().unwrap().deposited_cells(), 1);
            let o = game.grass_observation().unwrap();
            assert_eq!(o.recovered, 0);
            assert!(o.rooting.iter().all(|a| a.growth_ms == 0));
            advance_to(&mut game, 360);
            let o = game.grass_observation().unwrap();
            if y == 3 {
                assert_eq!(o.recovered, 1);
                assert_eq!(tissue(&o, 1).cell, [89, 2]);
            }
            assert!(game.terrain_diagnostics().issues.is_empty());
        }
    }
    let mut game = falling();
    advance_to(&mut game, 153);
    cut(&mut game, 89, 2);
    advance(&mut game, 1);
    assert!(game.grass_observation().unwrap().rooting.is_empty());
    advance_to(&mut game, 180);
    let o = game.grass_observation().unwrap();
    assert_eq!(o.recovered, 0);
    let l = game.grass.as_ref().unwrap().plants.observe().ledger;
    assert!((1..16).contains(&l.roots[&1].offered[0]));
}

#[test]
fn only_a_funded_runner_can_pay_without_root_intake() {
    // Isolate a single full runner at the very same release site. This
    // admitted tissue has no root or shoot with which to pool its stores.
    for reserves in [[10; 3], [10, 8, 10], [10, 10, 8]] {
        let mut game = planted();
        let bed = game.grass.as_mut().unwrap();
        let policy = bed.primary().clone();
        let r = field(&game.world, policy.support.body, bed.availability).unwrap();
        bed.plants.remove_many(&[1, 2]).unwrap();
        bed.poses.remove(&1);
        bed.poses.remove(&2);
        let id = bed
            .plants
            .seed(
                plants::grass::POLICY,
                Role::Runner,
                1,
                policy.origin,
                Some(policy.support),
                reserves,
                &Habitat(&r, None),
            )
            .unwrap();
        let organism = bed
            .plants
            .observe()
            .tissues
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .organism;
        bed.policies.insert(organism, policy);
        bed.refresh_poses(&game.world);
        cut(&mut game, 92, 2);
        for second in 1..=3 {
            advance_to(&mut game, second * 60);
            let bed = game.grass.as_ref().unwrap();
            let ledger = bed.plants.observe().ledger;
            assert!(!ledger.roots.contains_key(&id));
            if second < 3 {
                let o = game.grass_observation().unwrap();
                assert_eq!(tissue(&o, id).stores, reserves.map(|v| v - second as u64));
            }
        }
        let o = game.grass_observation().unwrap();
        if reserves == [10; 3] {
            assert_eq!((o.recovered, o.growth), (1, [6; 3]));
            let root = o
                .tissues
                .iter()
                .find(|t| t.organism == organism && t.role == Role::Root)
                .unwrap();
            assert_eq!(root.support, tissue(&o, id).support);
            assert_eq!(root.cell, [89, 3]);
            advance_to(&mut game, 240);
            assert!(game.grass.as_ref().unwrap().plants.observe().ledger.roots[&root.id].eligible);
        } else {
            assert_eq!((o.recovered, o.growth), (0, [0; 3]));
            assert_eq!(o.rooting[0].phase, "Refused(Unaffordable)");
            assert_eq!(tissue(&o, id).stores, reserves.map(|v| v - 3));
        }
    }
}

#[test]
fn a_beam_can_kill_the_touching_root_and_a_shoot_cannot_replace_it() {
    let mut game = falling();
    advance_to(&mut game, 141);
    let before = game.grass_observation().unwrap();
    assert!(before.rooting[0].growth_ms > 0);
    game.grass.as_mut().unwrap().prepare_damage(&mut game.world);
    let p = tissue(&before, 1).pose;
    let right = Vec2::new(p.up.y, -p.up.x);
    damage_tests::pulse(&mut game, p.position + p.up * 0.10 - right * 0.18, right);
    let cut = game.grass_observation().unwrap();
    assert!(cut.damage.laser_work > 0.);
    assert_eq!(tissue(&cut, 1).health, 0);
    assert!(tissue(&cut, 2).health > 0);
    assert!(cut.rooting.is_empty());
    advance_to(&mut game, 600);
    let o = game.grass_observation().unwrap();
    assert_eq!(o.recovered, 0);
    assert!(o.tissues.iter().all(|t| t.id != 1));
    assert_eq!(tissue(&o, 2).support, None);
    assert!(o.rooting.is_empty());
}

#[test]
fn darkness_and_capacity_do_not_grant_a_free_root_or_a_second_lifetime() {
    let mut game = falling();
    advance_to(&mut game, 119);
    let mut bright = game.clone();
    advance(&mut bright, 1);
    let light = bright.grass_observation().unwrap().sunlight.unwrap();
    let ray = light.samples.iter().find(|s| s.tissue == 2).unwrap();
    assert!(ray.intensity > 0);
    block(
        &mut game.world,
        90901,
        ray.origin + ray.direction * 4.,
        0.25,
    );
    advance(&mut game, 1);
    let o = game.grass_observation().unwrap();
    assert_eq!(o.sunlight.as_ref().unwrap().intensity(2), 0);
    assert!(tissue(&o, 2).shade_seconds > 0);
    assert!(tissue(&o, 2).stores[2] < tissue(&bright.grass_observation().unwrap(), 2).stores[2]);
    game.grass.as_mut().unwrap().support_limit =
        o.tissues.iter().filter(|t| t.support == Some(102)).count();
    advance_to(&mut game, 180);
    let held = game.grass_observation().unwrap();
    assert_eq!(held.recovered, 0);
    assert_eq!(held.growth, [0; 3]);
    assert_eq!(held.rooting[0].phase, "Refused(TissueLimit)");
    assert_eq!(tissue(&held, 1).support, None);
    assert!(held.tissues.len() <= 42);
    let hash = game.planet_terrain(2).unwrap().hash();
    game.grass.as_mut().unwrap().plants.damage(1, 100).unwrap();
    advance_to(&mut game, 600);
    let o = game.grass_observation().unwrap();
    assert!(o.tissues.iter().all(|t| t.id != 1));
    assert_eq!(hash, game.planet_terrain(2).unwrap().hash());
    assert_eq!(o.recovered, 0);
}

#[test]
fn a_new_cut_does_not_keep_old_progress_or_renew_the_root_allowance() {
    let mut game = falling();
    advance_to(&mut game, 210);
    let o = game.grass_observation().unwrap();
    assert_eq!(o.recovered, 1);
    let grown = o
        .tissues
        .iter()
        .find(|t| t.support == Some(102) && t.cell == [89, 3])
        .unwrap();
    cut(&mut game, 89, 2);
    cut(&mut game, 89, 3);
    advance(&mut game, 1);
    let loose = game.grass_observation().unwrap();
    assert_eq!(loose.recovered, 1);
    for id in [1, 2, grown.id] {
        assert_eq!(tissue(&loose, id).support, None);
        assert_eq!(tissue(&loose, id).stores, tissue(&o, id).stores);
    }
    assert!(loose.rooting.is_empty());
    advance_to(&mut game, 240);
    let ledger = game.grass.as_ref().unwrap().plants.observe().ledger;
    for id in [1, grown.id] {
        assert!((8..16).contains(&ledger.roots[&id].offered[0]));
    }
    let bed = game.grass.as_ref().unwrap();
    assert!(bed.recovery.as_ref().unwrap().offsets.is_empty());
    assert!(bed.clips.len() <= bed.plants.observe().config.max_tissues);
}

#[test]
fn sliding_and_an_occupied_destination_each_break_the_settling_window() {
    let mut game = falling();
    advance_to(&mut game, 112);
    let mut sliding = game.clone();
    let bed = sliding.grass.as_mut().unwrap();
    let clip = &mut bed.clips[0];
    assert!(clip.landed());
    let pose = bed.poses.get_mut(&1).unwrap();
    let tangent = Vec2::new(-pose.up.y, pose.up.x);
    // A transverse kick while just above this same bank. It must first
    // pass the swept contact test and cannot keep the old settle time.
    pose.velocity += tangent * 15. - pose.up * 2.;
    clip.clear_rest();
    advance(&mut sliding, 2);
    assert!(sliding.grass_observation().unwrap().rooting.is_empty());
    assert!(!sliding.grass.as_ref().unwrap().clips[0].landed());

    let bed = game.grass.as_ref().unwrap();
    let site = bed.recovery.as_ref().unwrap().points[&1].site;
    let r = field(&game.world, site.support.body, bed.availability).unwrap();
    let at = position(&r, site.below().unwrap());
    block(&mut game.world, 90902, at, 0.3);
    advance(&mut game, 1);
    let o = game.grass_observation().unwrap();
    assert_eq!(o.rooting[0].phase, "Refused(Space)");
    assert_eq!((o.rooting[0].settled_ms, o.rooting[0].growth_ms), (0, 0));
    assert_eq!(
        game.world
            .physics
            .world
            .motion(physics::primary_body(PhysicsId::new(90902)))
            .unwrap()
            .position,
        at
    );
    advance_to(&mut game, 180);
    assert_eq!(game.grass_observation().unwrap().recovered, 0);
}
