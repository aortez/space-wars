use super::*;
use crate::surface_sortie::SurfaceSortieScenario as Match;
use engine_common::Scenario;
use engine_terrain::{Brush, EditMode, TerrainEdit};
use engine_water::planetary::{
    PlanetPose, PlanetWaterSpec, PlanetaryWaterConfig, PlanetaryWaterWorld,
};
use std::time::Duration;

fn step(state: &mut SurfaceSortieState) {
    Match::step(state, &[], Duration::from_nanos(16_666_667));
}

fn start() -> SurfaceSortieState {
    let mut game = Match::init_material_match(18);
    game.enable_seeded_atmospheres(18);
    game.enable_seeded_wind(18);
    game.enable_seeded_planet_water(18);
    game
}

fn residents(game: &SurfaceSortieState) -> Vec<LakeFish> {
    game.lake_fish().collect()
}

#[test]
fn wildlife_is_optional_and_rotating_fish_follow_water_without_changing_it() {
    let mut dry = Match::init_material_match(18);
    dry.enable_lake_wildlife();
    assert!(!dry.wildlife_enabled());
    let mut quiet = start();
    assert!(!quiet.wildlife_enabled());
    let mut live = quiet.clone();
    live.enable_lake_wildlife();
    let original = residents(&live);
    assert_eq!(original.len(), COUNT);
    assert!(original.iter().all(|f| f.planet == 1));
    let mut movement = 0.;
    for tick in 0..900 {
        step(&mut quiet);
        step(&mut live);
        let lake = &live.world.planetary_water().unwrap().planets()[0];
        let other = &quiet.world.planetary_water().unwrap().planets()[0];
        assert_eq!(lake.volumes(), other.volumes());
        assert_eq!(lake.face_velocities(), other.face_velocities());
        assert_eq!(live.planets(), quiet.planets());
        let fish = residents(&live);
        assert_eq!(fish.len(), COUNT);
        for f in &fish {
            assert!(f.depth >= 0.43 && f.clearance >= 0.43);
            assert!(live.world.is_world_point_wet(f.planet, f.position, 0.1));
        }
        if tick == 0 {
            movement = lake.pose().world_to_local_polar(fish[0].position).1;
        }
        if tick == 200 {
            let angle = lake.pose().world_to_local_polar(fish[0].position).1;
            assert!((angle - movement).abs() > 0.01);
        }
    }
    assert_ne!(residents(&live), original);
    let mut copy = live.clone();
    live.enable_lake_wildlife();
    for _ in 0..90 {
        let _ = Match::player_frame(&live, 0);
        step(&mut live);
        step(&mut copy);
        assert_eq!(residents(&live), residents(&copy));
    }
}

#[test]
fn storm_drives_the_school_deeper_then_fish_return_to_the_upper_water() {
    let mut calm = start();
    calm.enable_lake_wildlife();
    let mut storm = calm.clone();
    storm.enable_seeded_storms(18);
    let depth = |game: &SurfaceSortieState| {
        assert_eq!(game.lake_fish().count(), COUNT);
        game.lake_fish().map(|f| f.depth).sum::<f32>() / COUNT as f32
    };
    let mut dive = 0_f32;
    for tick in 0..60 * 60 {
        step(&mut calm);
        step(&mut storm);
        dive = dive.max(depth(&storm) - depth(&calm));
        if matches!(tick, 120 | 840 | 1200) {
            eprintln!(
                "fish {:.1}s calm {:.2} storm {:.2}",
                tick as f32 / 60.,
                depth(&calm),
                depth(&storm)
            );
        }
    }
    assert!(dive > 1.);
    assert!(depth(&storm) < depth(&calm) + 0.8);
}

#[test]
fn fish_survive_a_real_bed_edit_and_never_reappear_after_the_lake_drains() {
    let mut game = start();
    game.enable_lake_wildlife();
    let fish = residents(&game);
    let lake = &game.world.planetary_water().unwrap().planets()[0];
    let angle = lake.pose().world_to_local_polar(fish[0].position).1;
    let bed = lake.bed_radii()[lake.angle_to_column(angle)] as f32;
    let center = game
        .planet_terrain(1)
        .unwrap()
        .local_to_cell(Vec2::from_radians(angle as f32) * (bed - 0.5))
        .unwrap();
    let total = game.planetary_water_diagnostics().unwrap().total_volume;
    game.world
        .queue_planet_edit(
            1,
            TerrainEdit {
                brush: Brush::Circle { center, radius: 5 },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    for _ in 0..300 {
        step(&mut game);
    }
    let info = game.planetary_water_diagnostics().unwrap();
    assert!(info.crater_syncs > 0);
    assert!((info.total_volume - total).abs() < 1e-5);
    assert_eq!(game.lake_fish().count(), COUNT);
    let mut last = COUNT;
    for _ in 0..600 {
        game.world
            .planetary_water_mut()
            .unwrap()
            .evaporate(0, 1e6, |_, _| 0.035)
            .unwrap();
        step(&mut game);
        let count = game.lake_fish().count();
        assert!(count <= last);
        last = count;
        assert!(
            game.lake_fish()
                .all(|f| f.depth >= 0.43 && f.clearance >= 0.43)
        );
    }
    assert_eq!(last, 0);
    game.world
        .planetary_water_mut()
        .unwrap()
        .fill_to_surface_radius(0, bed as f64 + 5.)
        .unwrap();
    step(&mut game);
    game.enable_lake_wildlife();
    assert_eq!(game.lake_fish().count(), 0);
}

#[test]
fn fish_cannot_cross_a_dry_barrier_or_swim_in_an_isolated_puddle() {
    let spec = PlanetWaterSpec::uniform_circle(
        PlanetPose::default(),
        40.,
        128,
        engine_rapier::SURFACE_GRAVITY as f64,
    );
    let mut world = PlanetaryWaterWorld::new(PlanetaryWaterConfig::default(), vec![spec]).unwrap();
    world.fill_to_surface_radius(0, 40.5).unwrap();
    assert!(School::new(&world.planets()[0], 0, 0).is_none());
    world.fill_to_surface_radius(0, 45.).unwrap();
    let mut school = School::new(&world.planets()[0], 0, 0).unwrap();
    let mut bed = vec![40.; 128];
    for i in [4, 124] {
        bed[i] = 0.;
    }
    world.update_bed_radii(0, &bed).unwrap();
    let lake = &world.planets()[0];
    assert!(lane(lake, lake.column_angle(124)).is_none());
    for _ in 0..1600 {
        school.advance(lake, None, 1. / 60.);
        for fish in school.fish {
            let f = fish.unwrap();
            let col = lake.angle_to_column(f.angle);
            assert!(col < 4 || col > 124);
            assert!(lane(lake, f.angle).is_some());
        }
    }
}

#[test]
fn falling_water_drives_the_school_back_to_the_deep_end_of_a_connected_pool() {
    // A bowl straddling angle zero with a 5 m deep refuge in the middle.
    let arc = |angle: f64| ((angle + PI).rem_euclid(TAU) - PI).abs() * 40.;
    let spec = PlanetWaterSpec::from_bed_sampler(
        PlanetPose::default(),
        512,
        40.,
        engine_rapier::SURFACE_GRAVITY as f64,
        4.,
        |angle| 40. + (arc(angle) * 0.22).min(6.),
    );
    let mut world = PlanetaryWaterWorld::new(PlanetaryWaterConfig::default(), vec![spec]).unwrap();
    world.fill_to_surface_radius(0, 45.).unwrap();
    let mut school = School::new(&world.planets()[0], 0, 0).unwrap();
    let volume = world.planets()[0].total_volume();
    let mut farthest = 0_f64;
    for tick in 0..1020 {
        // Let the school explore the shelf, then lower the lake by 3.6 m.
        if tick >= 300 {
            world.evaporate(0, 1e6, |_, _| 0.005).unwrap();
        }
        let lake = &world.planets()[0];
        school.advance(lake, None, 1. / 60.);
        for f in school.fish {
            let fish = f.unwrap_or_else(|| panic!("stranded on tick {tick}"));
            farthest = farthest.max(arc(fish.angle));
            assert!(lane(lake, fish.angle).is_some());
        }
    }
    let lake = &world.planets()[0];
    assert!((lake.total_volume() + lake.vapor_volume() - volume).abs() < 1e-6);
    assert!(farthest > 6., "only swam {farthest} m from center");
    assert!(school.fish.iter().flatten().all(|f| arc(f.angle) < 2.5));
}

/// Put the suit on a free fall over the school. Everything after release
/// runs through the usual planet, buoyancy and swimming steps.
fn splashdown() -> SurfaceSortieState {
    let mut game = start();
    game.enable_lake_wildlife();
    assert!(game.enable_planetary_start());
    // Planetary Start may widen the orbits. Read the lake after its first sync.
    step(&mut game);
    let lake = &game.world.planetary_water().unwrap().planets()[0];
    let mean = game.lake_fish().fold(Vec2::ZERO, |sum, f| sum + f.position) / COUNT as f32;
    let pose = lake.pose();
    let angle = pose.world_to_local_polar(mean).1;
    let radius = lake.surface_radius_at(lake.angle_to_column(angle)) + 2.;
    let up = pose.radial_dir(angle);
    let position = pose.world_point(radius, angle);
    let velocity = pose.surface_velocity(radius, angle) - up * 4.;
    let body = game.pilots[0].body().unwrap().body();
    let physics = &mut game.world.physics.world;
    assert!(physics.set_pose(body, position, libm::atan2f(-up.x, up.y), true));
    assert!(physics.set_velocity(body, velocity, pose.omega as f32, true));
    game
}

#[test]
fn a_real_splash_frightens_the_school_then_they_explore_a_quiet_suit() {
    let mut game = splashdown();
    let mut alone = game.clone();
    alone.world.planetary_water.as_mut().unwrap().schools = None;
    let spread = |s: &SurfaceSortieState| {
        let school = residents(s);
        let mut width = 0_f32;
        for a in &school {
            for b in &school {
                width = width.max(a.position.distance_to(b.position));
            }
        }
        width
    };
    let before = spread(&game);
    let mut widest = before;
    let mut reactions = [0; 3];
    let mut watched = 0;
    for _ in 0..720 {
        step(&mut game);
        step(&mut alone);
        widest = widest.max(spread(&game));
        let swimmer = game.spaceling_snapshot(0).unwrap();
        assert_eq!(Some(swimmer), alone.spaceling_snapshot(0));
        if swimmer.swimming
            && game
                .watch_lake_fish(swimmer.motion.position, swimmer.motion.angle)
                .is_some()
        {
            watched += 1;
        }
        for f in game.lake_fish() {
            match f.behavior {
                Behavior::Fleeing => reactions[0] += 1,
                Behavior::Regrouping => reactions[1] += 1,
                Behavior::Curious => reactions[2] += 1,
                _ => {}
            }
            assert!(f.depth >= 0.43 && f.clearance >= 0.43);
        }
    }
    assert!(game.planetary_water_diagnostics().unwrap().entry_splashes > 0);
    assert_eq!(game.lake_fish().count(), COUNT);
    assert!(reactions.iter().all(|&r| r > 0), "{reactions:?}");
    assert!(watched > 60);
    assert!(widest > before + 2., "school stayed together during entry");
    assert!(spread(&game) < widest - 2., "school did not regroup");
}

#[test]
fn a_splash_across_the_seam_reaches_only_the_connected_pool() {
    let spec = PlanetWaterSpec::uniform_circle(
        PlanetPose::default(),
        40.,
        256,
        engine_rapier::SURFACE_GRAVITY as f64,
    );
    let mut world = PlanetaryWaterWorld::new(PlanetaryWaterConfig::default(), vec![spec]).unwrap();
    world.fill_to_surface_radius(0, 45.).unwrap();
    let mut school = School::new(&world.planets()[0], 0, 0).unwrap();
    let mut bed = vec![40.; 256];
    bed[2] = 0.;
    world.update_bed_radii(0, &bed).unwrap();
    let lake = &world.planets()[0];
    let splash = lake.column_angle(255);
    let near = lake.column_angle(0);
    let separated = lake.column_angle(4);
    assert!(connected(lake, near, splash));
    assert!(!connected(lake, separated, splash));
    let mut fish = school.fish[0].unwrap();
    fish.angle = near;
    school.fish = [None; COUNT];
    school.fish[0] = Some(fish);
    fish.angle = separated;
    school.fish[1] = Some(fish);
    school.splash(lake, splash, 0.06);
    school.advance(lake, None, 1. / 60.);
    assert_eq!(
        school.fish[0].unwrap().instinct.behavior(),
        Behavior::Fleeing
    );
    assert_eq!(
        school.fish[1].unwrap().instinct.behavior(),
        Behavior::Cruising
    );
    for _ in 0..75 {
        school.advance(lake, None, 1. / 60.);
    }
    assert_eq!(
        school.fish[0].unwrap().instinct.behavior(),
        Behavior::Cruising
    );
}
