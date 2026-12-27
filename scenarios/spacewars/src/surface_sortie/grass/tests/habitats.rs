use super::*;
use crate::atmosphere::Profile;
use MatchClimate::*;

pub(super) fn planted(seed: u64, choice: MatchClimate) -> SurfaceSortieState {
    let mut game = SurfaceSortieScenario::init_material_match(seed);
    game.enable_seeded_atmospheres(seed);
    game.enable_seeded_planet_water(seed);
    game.enable_match_plants_with_climate(choice);
    game
}

#[test]
fn air_lakes_and_climates_have_independent_seed_streams() {
    let mut wet_thin = false;
    let mut dry_thick = false;
    for seed in 0..12 {
        let mut lakes = SurfaceSortieScenario::init_material_match(seed);
        let mut air = lakes.clone();
        let mut both = lakes.clone();
        air.enable_seeded_atmospheres(seed);
        lakes.enable_seeded_planet_water(seed);
        both.enable_seeded_atmospheres(seed);
        both.enable_seeded_planet_water(seed);
        assert_eq!(air.atmosphere_profiles(), both.atmosphere_profiles());
        assert_eq!(lakes.wet_planet_indices(), both.wet_planet_indices());
        for i in 0..3 {
            assert_eq!(lakes.planet_terrain(i), both.planet_terrain(i));
            let wet = both.wet_planet_indices().contains(&i);
            wet_thin |= wet && both.atmosphere_profiles()[i] == Profile::Thin;
            dry_thick |= !wet && both.atmosphere_profiles()[i] == Profile::Thick;
        }
        let volumes = |s: &SurfaceSortieState| {
            s.world
                .planetary_water()
                .unwrap()
                .planets()
                .iter()
                .map(|p| p.volumes().to_vec())
                .collect::<Vec<_>>()
        };
        assert_eq!(volumes(&lakes), volumes(&both));
        for game in [&mut air, &mut lakes, &mut both] {
            game.enable_match_plants();
        }
        let profiles = &both.match_planting().unwrap().planet_climates;
        assert_eq!(profiles, &air.match_planting().unwrap().planet_climates);
        assert_eq!(profiles, &lakes.match_planting().unwrap().planet_climates);
        assert_eq!(profiles.len(), 3);
        assert!(!profiles.contains(&Varied));
        assert!(
            profiles
                .iter()
                .enumerate()
                .all(|(i, c)| !profiles[..i].contains(c))
        );
    }
    assert!(wet_thin && dry_thick);
    assert_ne!(
        crate::climate::assignments(7, 5, Varied),
        crate::climate::assignments(42, 5, Varied)
    );
}

#[test]
fn presets_keep_the_same_world_and_initial_plants() {
    let reference = planted(7, Varied);
    for choice in [Mild, Humid, Arid, Frost] {
        let mut game = planted(7, choice);
        game.enable_match_plants(); // A repeated setup cannot replace the choice.
        let setup = game.match_planting().unwrap();
        assert_eq!(setup.climate, choice);
        assert_eq!(setup.planet_climates, [choice; 3]);
        assert_eq!(setup.hash, reference.match_planting().unwrap().hash);
        assert_eq!(game.planets(), reference.planets());
        assert_eq!(game.grass_observation(), reference.grass_observation());
        assert_eq!(game.atmosphere_profiles(), reference.atmosphere_profiles());
        assert_eq!(game.wet_planet_indices(), reference.wet_planet_indices());
        advance(&mut game, 60);
        let bed = game.grass_observation().unwrap();
        assert_eq!(
            bed.habitat.len(),
            reference
                .grass_observation()
                .unwrap()
                .tissues
                .iter()
                .filter(|t| matches!(t.role, Role::Root | Role::Moss))
                .count()
        );
        assert!(bed.habitat.iter().all(|s| s.climate == choice));
    }
}

#[test]
fn a_lake_sustains_an_arid_patch_on_the_same_terrain() {
    let mut wet = planted(67, Arid);
    let mut dry = wet.clone();
    // Drain the lake after setup to keep the basin, sites and starter stores identical.
    dry.world.planetary_water = None;
    let patch = wet.match_planting().unwrap().moss[0].clone();
    let id = patch.tissues[0];
    advance(&mut wet, 60);
    advance(&mut dry, 60);
    let a = wet.grass_observation().unwrap();
    let b = dry.grass_observation().unwrap();
    let sample = |o: &GrassObservation| *o.habitat.iter().find(|s| s.tissue == id).unwrap();
    let (lake, inland) = (sample(&a), sample(&b));
    assert_eq!(lake.planet, patch.planet);
    assert_eq!(lake.air, inland.air);
    assert_eq!(lake.temperature_c, inland.temperature_c);
    assert!(lake.shore > 0 && lake.water > inland.water);
    assert_eq!((inland.shore, inland.water), (0, 0));
    assert_eq!(a.contacts, b.contacts);
    assert!(a.offered[1] > b.offered[1]);
    assert!(a.moss.unwrap().offered[1] > b.moss.unwrap().offered[1]);

    #[cfg(feature = "plant-qualification")]
    {
        let support = a.tissues.iter().find(|t| t.id == id).unwrap().support;
        let living = |game: &mut SurfaceSortieState| {
            advance(game, 179 * 60);
            let bed = game.grass_observation().unwrap();
            assert_eq!(bed.tick, 180);
            bed.tissues
                .iter()
                .filter(|t| t.health > 0 && t.support == support)
                .count()
        };
        assert!(living(&mut wet) > a.tissues.iter().filter(|t| t.support == support).count());
        assert_eq!(living(&mut dry), 0);
    }
}

#[test]
fn disabling_air_removes_the_pressure_penalty_while_vacuum_stops_intake() {
    let mut game = planted(7, Humid);
    let mut off = SurfaceSortieScenario::init_material_match(7);
    off.enable_seeded_planet_water(7);
    off.enable_match_plants_with_climate(Humid);
    advance(&mut game, 60);
    advance(&mut off, 60);
    let on = game.grass_observation().unwrap();
    let neutral = off.grass_observation().unwrap();
    assert!(
        neutral
            .habitat
            .iter()
            .all(|s| s.air.is_none() && s.water > 0)
    );
    let mut vacuum = false;
    for site in &on.habitat {
        if game.atmosphere_profiles()[site.planet] == Profile::Airless {
            vacuum = true;
            assert_eq!((site.air, site.water), (Some(0), 0));
        }
    }
    assert!(vacuum);
    assert!(on.offered[1] < neutral.offered[1]);
}

#[test]
fn frost_locks_up_the_same_shore_water_after_sunset() {
    let mut game = planted(7, Frost);
    advance(&mut game, 60);
    let noon = game.grass_observation().unwrap().habitat[0];
    assert!(noon.sunlit && noon.temperature_c > 0 && noon.water > 0);
    advance(&mut game, 59 * 60);
    let dusk = game
        .grass_observation()
        .unwrap()
        .habitat
        .into_iter()
        .find(|s| s.tissue == noon.tissue)
        .unwrap();
    assert!(dusk.shore > 0 && dusk.air == noon.air);
    assert!(!dusk.sunlit && dusk.temperature_c <= 0);
    assert_eq!(dusk.water, 0);
}

#[test]
fn inland_rain_helps_roots_until_the_bed_dries() {
    let mut game = SurfaceSortieScenario::init_material_match(94);
    game.enable_seeded_atmospheres(94);
    game.enable_seeded_planet_water(94);
    game.enable_water_cycle(Mild);
    game.enable_match_plants_with_climate(Mild);
    let initial = game.planetary_water_diagnostics().unwrap();
    let supplied = game.world.planetary_water().unwrap().ledger().added;
    let mut peak = 0f64;
    let mut inland = false;
    let mut previous = initial;
    for second in 1..=210 {
        advance(&mut game, 60);
        let d = game.planetary_water_diagnostics().unwrap();
        let sum =
            d.surface_volume + d.droplet_volume + d.vapor_volume + d.cloud_volume + d.soil_volume;
        assert!((initial.total_volume - sum).abs() < 1e-6);
        assert!(d.transpiration >= previous.transpiration);
        if second <= 90 {
            assert_eq!((d.soil_volume, d.transpiration), (0., 0.));
        }
        peak = peak.max(d.soil_volume);
        let bed = game.grass.as_ref().unwrap();
        if d.transpiration > previous.transpiration {
            let o = bed.plants.observe();
            for s in &bed.habitat {
                if s.shore != 0 || s.soil_moisture == 0 {
                    continue;
                }
                // Even full-density Mild air supplies at most 780 thousandths inland.
                let base = 780_u16;
                let Some(root) = o.tissues.iter().find(|t| t.id == s.tissue) else {
                    continue;
                };
                let renewable =
                    o.config.root_intake_per_size[1] * u64::from(root.size) * u64::from(base)
                        / 1000;
                inland |= o.ledger.roots[&s.tissue].accepted[1] > renewable;
            }
        }
        if second == 120 {
            // A crater through the bed releases the same water exactly once.
            let mut cut = game.clone();
            let center = origin(&cut);
            cut.world
                .queue_planet_edit(
                    0,
                    TerrainEdit {
                        brush: Brush::Circle { center, radius: 5 },
                        mode: EditMode::Remove,
                    },
                )
                .unwrap();
            advance(&mut cut, 2);
            let after = cut.planetary_water_diagnostics().unwrap();
            assert!(d.soil_volume > 0.8);
            assert_eq!(after.soil_volume, 0.);
            assert!((after.total_volume - d.total_volume).abs() < 1e-6);
        }
        previous = d;
    }
    assert!(peak > 0.8 && inland);
    assert_eq!(previous.soil_volume, 0.);
    assert!(previous.transpiration > 0.3);
    assert!(
        game.grass_observation()
            .unwrap()
            .habitat
            .iter()
            .all(|s| s.soil_moisture == 0)
    );
    assert_eq!(
        game.world.planetary_water().unwrap().ledger().added,
        supplied
    );
}
