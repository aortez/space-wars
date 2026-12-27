mod impacts;
mod transitions;
use super::super::{sunlight::GRASS_NAMESPACE, transfer::exposure};
use super::*;

fn mixed(seed: u64) -> SurfaceSortieState {
    SurfaceSortieScenario::init_moss_fixture(seed, None).unwrap()
}

fn tissue(o: &GrassObservation, id: u64) -> &GrassTissue {
    o.tissues.iter().find(|t| t.id == id).unwrap()
}

#[test]
fn seeded_pairs_keep_the_original_minerals_actors_and_grass_bed() {
    let mut bearings = BTreeSet::new();
    for seed in 0..=20 {
        let game = mixed(seed);
        let grass = fixture(seed);
        assert_eq!(game.planets(), grass.planets());
        assert_eq!(game.world.ships[0].position, grass.world.ships[0].position);
        assert_eq!(
            game.world.physics.world.collider_count(),
            grass.world.physics.world.collider_count()
        );
        assert_eq!(
            game.planet_terrain(0).unwrap().cells(),
            grass.planet_terrain(0).unwrap().cells()
        );
        let o = game.grass_observation().unwrap();
        assert_eq!(o, mixed(seed).grass_observation().unwrap());
        assert_eq!(o.origin, grass.grass_observation().unwrap().origin);
        assert!(grass.grass_observation().unwrap().moss.is_none());
        let m = o.moss.as_ref().unwrap();
        assert_eq!(m.patches.len(), 3);
        assert!(m.skipped_materials.is_empty());
        assert!(m.unsuitable_surface + m.obstructed + m.patches.len() <= 2 + 2 * 4 * 65);
        assert_eq!(o.tissues.len(), 7);
        assert_eq!(m.surfaces.len(), 6);
        assert_eq!(m.offered, [0; 3]);
        let r = uptake(&game.world, [1000; 2]).unwrap();
        for (patch, id) in m.patches.iter().zip([SOIL.id, ORE, ROCK]) {
            assert_eq!(
                (patch.material, patch.age, patch.reserves),
                (id.0, 8, [24; 3])
            );
            assert_eq!(patch.tissues.len(), 2);
            assert!(
                o.connections
                    .contains(&(patch.tissues[0], patch.tissues[1]))
            );
            for &key in &patch.tissues {
                let t = tissue(&o, key);
                let s = m.surfaces.iter().find(|s| s.tissue == key).unwrap();
                let up = [t.cell[0] - s.source[0], t.cell[1] - s.source[1]];
                bearings.insert(up);
                assert_eq!(biological_up(&game.world, &r, t.cell), Some(up));
                assert_eq!(
                    (t.role, t.size, t.health, t.stores),
                    (Role::Moss, 1, 100, [12; 3])
                );
                assert_eq!(moss::material(&r, s.source), Some(id));
                assert_eq!(s.material, id.0);
                assert_eq!(r.soil(s.source).is_some(), id == SOIL.id);
            }
        }
    }
    assert_eq!(bearings.len(), 4);
    let mut ordinary = SurfaceSortieScenario::init_material_match(7);
    assert!(ordinary.grass.is_none());
    ordinary.enable_match_plants();
    assert!(ordinary.grass_observation().unwrap().moss.is_some());
}

#[test]
fn real_obstructions_skip_sites_and_constructed_bodies_cannot_supply_moss() {
    let mut game = mixed(1);
    advance(&mut game, 1800);
    let tank = game.place_grass_tank(-5.).unwrap();
    assert!(game.request_base(0));
    advance(&mut game, 32);
    for actor in [
        tank.entity(),
        game.base(0).unwrap().id.entity().value(),
        physics::ship_entity(0).value(),
    ] {
        assert!(field(&game.world, actor, [1000; 2]).is_none());
    }
    let motion = game
        .world
        .physics
        .world
        .motion(game.world.physics.planet_body(0))
        .unwrap();
    terrain::place_rock(&mut game.world, motion);
    let id = game.world.terrain_fragments().next().unwrap().id();
    let rock = field(&game.world, id.value(), [1000; 2]).unwrap();
    assert_eq!(moss::material(&rock, [0, 0]), Some(ROCK));
    assert!(moss::anchor(&rock, [0, 1]).is_none());

    let mut game = fixture(7);
    let center = game.world.planets[0].position;
    block(&mut game.world, 90051, center, 80.);
    let site = Site {
        origin: origin(&game),
        up: game.grass.as_ref().unwrap().primary().up,
    };
    let old = game.grass_observation().unwrap();
    game.grass
        .as_mut()
        .unwrap()
        .establish_moss(&game.world, site);
    let rejected = game.grass_observation().unwrap();
    let report = rejected.moss.unwrap();
    assert_eq!(report.skipped_materials, [SOIL.id.0, ORE.0, ROCK.0]);
    assert_eq!(report.unsuitable_surface + report.obstructed, 522);
    assert!(report.obstructed >= 2);
    assert_eq!(old.tissues, rejected.tissues);
}

#[test]
fn one_clock_one_paid_claim_and_no_supply_from_pause_or_repeated_queries() {
    let mut game = mixed(7);
    let mut replay = game.clone();
    let before = game.grass_observation().unwrap();
    let bed = game.grass.as_ref().unwrap();
    let habitat = bed.moss.as_deref().unwrap();
    let current = bed.plants.observe();
    assert_eq!(
        (current.config.max_tissues, current.config.max_intents),
        (42, 1)
    );
    for t in &current.tissues {
        for _ in 0..50 {
            let e = exposure(&game.world, t, bed.availability, Some(habitat));
            assert_eq!(e.surface_contact, t.role == Role::Moss);
            assert_eq!(e.dirt_contact, t.role == Role::Root);
        }
    }
    SurfaceSortieScenario::step(&mut game, &[], Duration::ZERO);
    assert_eq!(game.grass_observation().unwrap(), before);
    advance(&mut game, 59);
    assert_eq!(game.grass_observation().unwrap().tick, 0);
    advance(&mut game, 1);
    let o = game.grass_observation().unwrap();
    let m = o.moss.as_ref().unwrap();
    assert_eq!((o.tick, m.simultaneous, m.surfaces.len()), (1, 1, 7));
    assert_eq!((m.offered, m.accepted), ([12, 12, 0], [12, 12, 0]));
    assert_eq!(o.growth, [20; 3]);
    assert_eq!(o.offered, [16, 16, 0]);
    assert_eq!(tissue(&o, 1).stores, [38, 38, 28]);
    assert_eq!(o.tissues.len(), 8);
    let new = o.tissues.last().unwrap();
    let parent = o.connections.iter().find(|(_, b)| *b == new.id).unwrap().0;
    assert_eq!(new.role, Role::Moss);
    let a = tissue(&o, parent).cell;
    assert_eq!(a[0].abs_diff(new.cell[0]) + a[1].abs_diff(new.cell[1]), 1);
    assert_eq!(tissue(&o, 2).stores, [2; 3]);
    advance(&mut game, 60);
    assert_eq!(
        game.grass_observation()
            .unwrap()
            .tissues
            .last()
            .unwrap()
            .role,
        Role::Shoot
    );
    advance(&mut replay, 120);
    assert_eq!(game.grass_observation(), replay.grass_observation());
}

#[test]
fn one_light_batch_tracks_day_night_and_grass_shade_at_the_shared_cap() {
    let mut game = mixed(7);
    let initial = game.grass_observation().unwrap();
    let mut days = Vec::new();
    let mut shaded = false;
    let mut paid = 0;
    let mut previous = initial.clone();
    for second in 1..=126 {
        advance(&mut game, 60);
        let o = game.grass_observation().unwrap();
        let m = o.moss.as_ref().unwrap();
        let light = o.sunlight.as_ref().unwrap();
        assert_eq!(o.tick, second);
        assert_eq!(light.status, SunStatus::Sampled);
        assert_eq!(light.step, 60 * second);
        assert!(o.tissues.len() <= 42 && m.surfaces.len() <= 21 && m.neighbor_checks <= 84);
        assert_eq!(
            o.tissues
                .iter()
                .map(|t| (t.support, t.cell))
                .collect::<BTreeSet<_>>()
                .len(),
            o.tissues.len()
        );
        assert_eq!(
            light.samples.len(),
            previous
                .tissues
                .iter()
                .filter(|t| matches!(t.role, Role::Shoot | Role::Moss))
                .count()
        );
        for sample in &light.samples {
            if tissue(&o, sample.tissue).role == Role::Moss {
                assert_eq!(sample.origin, tissue(&o, sample.tissue).pose.position);
                if let Some([GRASS_NAMESPACE, other]) = sample.blocker {
                    assert_eq!(tissue(&o, other).role, Role::Shoot);
                    shaded = true;
                }
            }
        }
        let n = 2 * previous.moss.as_ref().unwrap().surfaces.len() as u64;
        assert_eq!(m.offered, [n, n, 0]);
        assert!(m.accepted[0] <= m.offered[0] && m.accepted[1] <= m.offered[1]);
        if m.surfaces.len() > previous.moss.as_ref().unwrap().surfaces.len() {
            assert_eq!(o.growth, [20; 3]);
            paid += 1;
        }
        for s in &initial.moss.as_ref().unwrap().surfaces {
            assert!(m.surfaces.contains(s));
            let t = tissue(&o, s.tissue);
            let r = uptake(&game.world, [1000; 2]).unwrap();
            assert!(t.pose.position.distance_to(position(&r, t.cell)) < 0.001);
            assert!(t.stores.iter().all(|&v| v <= 24));
        }
        if matches!(second, 1 | 60 | 126) {
            days.push(light.intensity(2) > 0);
        }
        previous = o;
    }
    assert_eq!(days, [true, false, true]);
    assert!(shaded);
    assert_eq!(paid, 15);
    assert_eq!(previous.contacts, 7);
    assert_eq!(previous.moss.as_ref().unwrap().surfaces.len(), 21);
    assert!(previous.position.distance_to(initial.position) > 100.);
}

#[test]
fn two_plans_for_the_same_opening_pay_once_then_respect_its_occupant() {
    let mut game = mixed(8);
    let r = uptake(&game.world, [1000; 2]).unwrap();
    let env = Habitat(&r, None);
    let bed = game.grass.as_mut().unwrap();
    // Move the root one column right during setup. The original pair's
    // first legal -X step now coincides with the first shoot's target.
    let mut grass = bed.primary().clone();
    grass.origin[0] += 1;
    bed.plants.remove_many(&[1]).unwrap();
    bed.policies.clear();
    let root = grass.plant(&mut bed.plants, &env).unwrap();
    let o = bed.plants.observe();
    let target = [grass.origin[0], grass.origin[1] + 1];
    let m = bed.moss.as_ref().unwrap().policy.as_ref().unwrap();
    for plan in [grass.plan(&o, &env), m.plan(&o, &env)] {
        assert!(matches!(plan.intents.as_slice(),[plants::Intent::Grow{cell,..}] if *cell==target));
    }
    let organism = o.tissues.iter().find(|t| t.id == root).unwrap().organism;
    bed.policies.insert(organism, grass);
    bed.refresh_poses(&game.world);
    advance(&mut game, 60);
    let o = game.grass_observation().unwrap();
    assert_eq!(o.growth, [20; 3]);
    let owner = o.tissues.iter().find(|t| t.cell == target).unwrap();
    assert_eq!(owner.role, Role::Moss);
    let bed = game.grass.as_ref().unwrap();
    let r = uptake(&game.world, [1000; 2]).unwrap();
    let plan = bed
        .primary()
        .plan(&bed.plants.observe(), &Habitat(&r, None));
    assert!(
        plan.decisions
            .iter()
            .any(|d| d.cell == target && d.limit == plants::Limit::Occupied)
    );
    advance(&mut game, 60 * 18);
    let after = game.grass_observation().unwrap();
    assert_eq!(tissue(&after, owner.id).cell, target);
    assert_eq!(after.tissues.iter().filter(|t| t.cell == target).count(), 1);
    assert!(after.tissues.iter().any(|t| t.role == Role::Runner));
}

#[test]
fn a_shadow_is_local_even_when_a_lit_neighbor_can_share_stores() {
    let mut game = mixed(7);
    game.motion_preset = SurfaceMotionPreset::Stationary;
    game.world.planets[0].wrapper_omega = 0.;
    advance(&mut game, 60);
    let o = game.grass_observation().unwrap();
    let ray = o
        .sunlight
        .as_ref()
        .unwrap()
        .samples
        .iter()
        .find(|s| s.tissue == 2)
        .unwrap();
    assert_eq!(ray.intensity, 1000);
    block(&mut game.world, 90012, ray.origin + ray.direction * 4., 0.2);
    advance(&mut game, 65 * 60);
    let o = game.grass_observation().unwrap();
    assert_eq!(
        o.sunlight
            .as_ref()
            .unwrap()
            .samples
            .iter()
            .find(|s| s.tissue == 2)
            .unwrap()
            .blocker
            .unwrap()[0],
        90012
    );
    assert_eq!(
        (tissue(&o, 2).health, tissue(&o, 2).shade_seconds),
        (95, 65)
    );
    assert_eq!(
        (tissue(&o, 3).health, tissue(&o, 3).shade_seconds),
        (100, 0)
    );
    assert!(o.connections.contains(&(2, 3)));
    let mut sustained = game.clone();
    assert!(
        game.world
            .physics
            .world
            .remove_entity(PhysicsId::new(90012))
    );
    advance(&mut game, 60);
    let o = game.grass_observation().unwrap();
    assert_eq!(
        (tissue(&o, 2).health, tissue(&o, 2).shade_seconds),
        (100, 0)
    );
    advance(&mut sustained, 95 * 60);
    let o = sustained.grass_observation().unwrap();
    assert_eq!(tissue(&o, 2).health, 0);
    assert_eq!(tissue(&o, 3).health, 100);
    advance(&mut sustained, 5 * 60);
    assert!(
        sustained
            .grass_observation()
            .unwrap()
            .tissues
            .iter()
            .all(|t| t.id != 2)
    );
}

#[test]
fn a_surviving_piece_keeps_its_surface_in_the_new_material_frame() {
    let mut game = mixed(8);
    let before = game.grass_observation().unwrap();
    game.split_grass_bed().unwrap();
    advance(&mut game, 1);
    let piece = game.world.terrain_fragments().next().unwrap().id().value();
    let after = game.grass_observation().unwrap();
    for id in [2, 3] {
        let t = tissue(&after, id);
        assert_eq!(t.support, Some(piece));
        assert_eq!(t.stores, tissue(&before, id).stores);
        let r = field(&game.world, piece, [1000; 2]).unwrap();
        let s = after
            .moss
            .as_ref()
            .unwrap()
            .surfaces
            .iter()
            .find(|s| s.tissue == id)
            .unwrap();
        assert_eq!(moss::material(&r, s.source), Some(SOIL.id));
        assert!(position(&r, t.cell).distance_to(t.pose.position) < 0.001);
    }
    advance(&mut game, 59);
    let o = game.grass.as_ref().unwrap().plants.observe();
    assert_eq!(o.ledger.surfaces[&2].offered, [2, 2, 0]);
}

#[test]
fn a_dry_surface_never_regenerates_a_patch_for_free() {
    let mut game = mixed(7);
    game.grass.as_mut().unwrap().availability = [500, 0];
    advance(&mut game, 60);
    let o = game.grass_observation().unwrap();
    let m = o.moss.unwrap();
    assert_eq!(m.offered, [6, 0, 0]);
    assert_eq!(m.accepted, m.offered);
    assert_eq!(o.offered, [8, 0, 0]);
    advance(&mut game, 200 * 60);
    let bed = game.grass.as_mut().unwrap();
    assert!(bed.moss.as_ref().unwrap().anchors.is_empty());
    bed.availability = [1000; 2];
    advance(&mut game, 12 * 60);
    let o = game.grass_observation().unwrap();
    assert!(o.tissues.iter().all(|t| t.role != Role::Moss));
    assert_eq!(o.moss.unwrap().offered, [0; 3]);
}

fn steady() -> SurfaceSortieState {
    let mut game = mixed(7);
    game.motion_preset = SurfaceMotionPreset::Stationary;
    game.world.planets[0].wrapper_omega = 0.;
    game
}

fn surface(o: &GrassObservation, id: u64) -> &MossSurface {
    o.moss
        .as_ref()
        .unwrap()
        .surfaces
        .iter()
        .find(|s| s.tissue == id)
        .unwrap()
}

fn remove(game: &mut SurfaceSortieState, [x, y]: [i32; 2]) {
    game.world
        .queue_planet_edit(
            0,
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

pub(in crate::surface_sortie::grass) fn cover(game: &mut SurfaceSortieState, id: u64) {
    let o = game.grass_observation().unwrap();
    let [x, y] = tissue(&o, id).cell;
    let f = &mut game.world.terrain.planets.get_mut(&0).unwrap().field;
    f.deposit_cells(&[CellDeposit {
        cell: Cell {
            material: ROCK,
            durability: 100,
        },
        coordinate: CellCoord::new(x, y),
        cell_size: f.cell_size(),
    }])
    .unwrap();
    terrain::refresh_planet_terrain(&mut game.world, 0);
}
