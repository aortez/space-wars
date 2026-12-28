use super::*;

fn world(seed: u64) -> SurfaceSortieState {
    let mut game = SurfaceSortieScenario::init_material_match(seed);
    game.enable_seeded_atmospheres(seed);
    game.enable_seeded_planet_water(seed);
    game.enable_water_cycle(MatchClimate::Mild);
    game.enable_match_plants_with_climate(MatchClimate::Mild);
    game
}

// Deliberate planting for this comparison only. Give the new root exactly
// the reserves of a grass seed. Regular growth has to pay for every shoot.
fn sow(game: &mut SurfaceSortieState, site: &BarrenSite) -> u64 {
    let bed = game.grass.as_mut().unwrap();
    let body = physics::planet_entity(site.planet).value();
    let r = field(&game.world, body, bed.availability).unwrap();
    let mut grass = Site {
        origin: CellCoord::new(site.origin[0], site.origin[1]),
        up: site.up,
    }
    .policy(r.assembly.plant_support());
    grass.traits.starting_reserves = [18; 3];
    let id = grass.plant(&mut bed.plants, &Habitat(&r, None)).unwrap();
    let o = bed.plants.observe();
    let root = o.tissues.iter().find(|t| t.id == id).unwrap();
    bed.policies.insert(root.organism, grass);
    bed.refresh_poses(&game.world);
    id
}

#[test]
fn a_bare_planet_supports_paid_growth_only_after_a_seed_arrives() {
    let mut bare = world(17);
    let site = bare.match_planting().unwrap().barren[0].clone();
    assert_eq!(site.planet, 2);
    let body = physics::planet_entity(site.planet).value();
    let mut sown = bare.clone();
    let root = sow(&mut sown, &site);
    assert_eq!(bare.match_planting(), sown.match_planting());
    let initial = sown.grass_observation().unwrap();
    let seedling = initial.tissues.iter().find(|t| t.id == root).unwrap();
    assert_eq!(seedling.cell, site.origin);
    assert_eq!(seedling.stores, [18; 3]);
    assert_eq!(seedling.support, Some(body));
    for _ in 0..10 {
        advance(&mut bare, 60);
        advance(&mut sown, 60);
        let control = bare.grass_observation().unwrap();
        assert!(control.tissues.iter().all(|t| t.support != Some(body)));
        assert!(control.habitat.iter().all(|h| h.planet != site.planet));
    }
    let grown = sown.grass_observation().unwrap();
    assert!(
        grown
            .habitat
            .iter()
            .any(|h| h.planet == site.planet && h.tissue == root && h.water > 0)
    );
    assert!(
        grown
            .tissues
            .iter()
            .any(|t| t.organism == seedling.organism && t.role == Role::Shoot && t.health == 100)
    );
    assert_eq!(
        bare.planet_terrain(site.planet),
        sown.planet_terrain(site.planet)
    );
}

#[test]
fn empty_soil_holds_water_until_excavated_without_feeding_a_root() {
    let mut game = world(17);
    let site = game.match_planting().unwrap().barren[0].clone();
    let cell = CellCoord::new(site.origin[0], site.origin[1]);
    // Let the live water grid discover soil through the terrain hash change.
    advance(&mut game, 1);
    let local = game.planet_terrain(site.planet).unwrap().cell_center(cell);
    let water = game.world.planetary_water.as_mut().unwrap();
    let index = water
        .slots
        .iter()
        .find(|s| s.planet_index == site.planet)
        .unwrap()
        .water_index;
    let pool = &water.world.planets()[index];
    let col = pool.angle_to_column(libm::atan2(f64::from(local.y), f64::from(local.x)));
    let depth = planetary_water::live::SOIL_DEPTH;
    let amount = pool.bed_radii()[col] * pool.dtheta() * depth * 0.5;
    water.world.add_column_volume(index, col, amount).unwrap();
    water.world.infiltrate(index, depth, depth).unwrap();
    let moist = moisture::at(&game.world, site.planet, cell).unwrap();
    assert_eq!(moist.saturation, 500);
    let before = game.planetary_water_diagnostics().unwrap();
    assert!((before.soil_volume - amount).abs() < 1e-6);
    let mut frame = RenderFrame::new(SurfaceSortieScenario::player_frame(&game, 0).camera);
    game.match_planting()
        .unwrap()
        .draw_moisture(&game.world, &mut frame);
    assert!(
        frame
            .layers
            .iter()
            .any(|layer| !layer.primitives.is_empty())
    );
    game.world
        .queue_planet_edit(
            site.planet,
            TerrainEdit {
                brush: Brush::Circle {
                    center: cell,
                    radius: 5,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    advance(&mut game, 2);
    assert!(moisture::at(&game.world, site.planet, cell).is_none());
    let after = game.planetary_water_diagnostics().unwrap();
    assert_eq!((after.soil_volume, after.transpiration), (0., 0.));
    assert!((before.total_volume - after.total_volume).abs() < 1e-6);
}
