//! Three simultaneous close-ups and an optional orbital view of the same step.
use crate::{
    render::Viewport,
    thruster_visual_tests::{raster, write_png},
};
use engine_common::{
    Camera2, RenderCircle, RenderColor, RenderPoint, RenderPrimitive, Scenario, Stroke,
};
use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
use std::time::Duration;

#[test]
fn rotating_moss_and_grass_share_the_planet_and_sun() {
    let directory = |key| {
        std::env::var_os(key).map(|path| {
            std::fs::create_dir_all(&path).unwrap();
            std::path::PathBuf::from(path)
        })
    };
    let output = directory("SPACEWARS_MOSS_ARTIFACTS");
    let frames = directory("SPACEWARS_MOSS_FRAMES");
    let mut state = SurfaceSortieScenario::init_moss_fixture(7, None).unwrap();
    let viewport = Viewport::new(768., 432.);
    for tick in 0..=126 * 60 {
        if tick != 0 {
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let checkpoint = matches!(tick, 0 | 1200 | 3600 | 7560);
        if !checkpoint && (frames.is_none() || tick % 20 != 0) {
            continue;
        }
        let bed = state.grass_observation().unwrap();
        let moss = bed.moss.as_ref().unwrap();
        let index = tick / 20;
        let tissue = |id| bed.tissues.iter().find(|t| t.id == id).unwrap().pose;
        let point = |p: engine_core::Vec2| RenderPoint::new(p.x, p.y);
        let frame =
            |camera| SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, None);
        assert_eq!(moss.patches.len(), 3);
        for (name, patch) in ["soil", "ore", "rock"].into_iter().zip(&moss.patches) {
            let a = tissue(patch.tissues[0]);
            let b = tissue(patch.tissues[1]);
            let (p, span) = if name == "soil" {
                (bed.position + bed.up * 0.6, 5.8)
            } else {
                ((a.position + b.position) * 0.5 - a.up * 0.25, 4.2)
            };
            let mut camera = Camera2::new(point(p), span);
            camera.rotation = Camera2::rotation_for_up(a.up.x, a.up.y);
            let image = raster(&frame(camera), viewport);
            if checkpoint {
                // Distinguish moss from grass blades, gold links and terrain
                // under both the daytime green and the shaded teal palette.
                let pixels = |bright| {
                    image
                        .as_slice()
                        .iter()
                        .filter(|p| p.r < 55 && p.g > 90 && p.b > 80 && (p.g > 140) == bright)
                        .count()
                };
                assert!(pixels(true) + pixels(false) > 400, "{name} at {tick}");
                if name == "soil" {
                    assert!(pixels(tick != 3600) > 400);
                }
                if let Some(dir) = &output {
                    write_png(&dir.join(format!("moss-{name}-{}.png", tick / 60)), &image);
                }
            }
            if let Some(dir) = &frames {
                write_png(&dir.join(format!("{name}-{index:03}.png")), &image);
            }
        }
        if let Some(dir) = &frames {
            let sun = state.solar_hazard().unwrap().position;
            let mut orbit = frame(Camera2::new(point(sun), 600.));
            let mut ring = |layer, center, radius, color| {
                orbit.push_primitive(
                    layer,
                    RenderPrimitive::Circle(RenderCircle {
                        center: point(center),
                        radius,
                        fill: None,
                        stroke: Some(Stroke::new(color, 2.)),
                    }),
                )
            };
            ring(
                -25,
                sun,
                state.planets()[0].orbit_radius,
                RenderColor::rgb(0.12, 0.2, 0.26),
            );
            for (patch, color) in moss.patches.iter().zip([
                RenderColor::rgb(0.54, 0.97, 0.71),
                RenderColor::rgb(1., 0.81, 0.34),
                RenderColor::rgb(0.47, 0.8, 1.),
            ]) {
                ring(15, tissue(patch.tissues[0]).position, 10., color);
            }
            write_png(
                &dir.join(format!("orbit-{index:03}.png")),
                &raster(&orbit, viewport),
            );
            println!(
                "moss-frame {index} {} {}",
                moss.surfaces.len(),
                bed.tissues
                    .iter()
                    .filter(|t| t.role == engine_core::plants::Role::Shoot)
                    .count()
            );
        }
        assert_eq!(bed, state.grass_observation().unwrap());
    }
}

#[test]
fn a_tank_flattens_exposed_moss_and_grass_on_the_rotating_bed() {
    use engine_core::plants::Role;
    use scenario_spacewars::tanks::TankCommand;

    let frames = std::env::var_os("SPACEWARS_MOSS_DAMAGE_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut state = SurfaceSortieScenario::init_moss_fixture(1, None).unwrap();
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..1800 {
        SurfaceSortieScenario::step(&mut state, &[], dt);
    }
    let tank = state.place_grass_tank(-5.).unwrap();
    let mut index = 0;
    for tick in 0..=900 {
        if tick > 0 {
            let driving = (61..=260).contains(&tick);
            assert!(state.command_grass_tank(
                tank,
                TankCommand {
                    drive: if driving { 1. } else { 0. },
                    brake: !driving,
                    ..Default::default()
                }
            ));
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        let checkpoint = matches!(tick, 60 | 300 | 900);
        if !checkpoint && (frames.is_none() || tick % (if tick <= 300 { 2 } else { 6 }) != 0) {
            continue;
        }
        let bed = state.grass_observation().unwrap();
        let center = bed.position + bed.up * 1.15;
        let mut camera = Camera2::new(RenderPoint::new(center.x, center.y), 9.8);
        camera.rotation = Camera2::rotation_for_up(bed.up.x, bed.up.y);
        let frame = SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, None);
        let image = raster(&frame, Viewport::new(960., 540.));
        if checkpoint {
            let dead = |role| bed.tissues.iter().any(|t| t.role == role && t.health == 0);
            assert_eq!(dead(Role::Moss), tick == 300);
            assert_eq!(dead(Role::Shoot), tick == 300);
            assert_eq!(bed, state.grass_observation().unwrap());
        }
        if let Some(dir) = &frames {
            write_png(&dir.join(format!("tank-{index:03}.png")), &image);
            println!(
                "tank {index} {tick} {} {}",
                bed.damage.failures, bed.retired
            );
            index += 1;
        }
    }
}

#[test]
fn both_match_views_show_moss_next_to_the_grass_on_the_ledge() {
    let frames = std::env::var_os("SPACEWARS_MATCH_MOSS_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let output = std::env::var_os("SPACEWARS_MOSS_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    state.enable_dirt_mode(engine_common::DirtMode::Angular);
    state.enable_match_plants();
    let id = state.match_planting().unwrap().moss[0].tissues[0];
    let mut pool = engine_common::RenderPointPool::new(1 << 20);
    let dt = Duration::from_nanos(16_666_667);
    // Five samples per second through growth, then every physics step
    // for the two seconds following the optional qualification cut.
    let ticks = (0..=1800).step_by(12).chain(1801..=1920);
    for (index, tick) in ticks.enumerate() {
        let checkpoint = matches!(tick, 0 | 1800 | 1920);
        if !checkpoint && frames.is_none() {
            continue;
        }
        while state.tick() < tick {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        let bed = state.grass_observation().unwrap();
        let mat = bed.tissues.iter().find(|t| t.id == id).unwrap().pose;
        let right = engine_core::Vec2::new(mat.up.y, -mat.up.x);
        let p = mat.position + right * 2.5 + mat.up * 0.45;
        let camera = Camera2::with_rotation(
            RenderPoint::new(p.x, p.y),
            6.6,
            Camera2::rotation_for_up(mat.up.x, mat.up.y),
        );
        for (player, w, h) in [(0, 800., 480.), (1, 1024., 768.)] {
            let view = Some(RenderPoint::new(w, h));
            let frame =
                SurfaceSortieScenario::player_frame_with_camera(&state, player, camera, view);
            let mut retained = SurfaceSortieScenario::player_frame_deferred(
                &state, player, camera, view, &mut pool,
            );
            retained.materialize_retained_groups();
            assert!(frame.layers == retained.layers);
            let image = raster(&frame, Viewport::new(w, h));
            if checkpoint && let Some(dir) = &output {
                write_png(&dir.join(format!("match-moss-{tick}-{player}.png")), &image);
            }
            if player == 0
                && let Some(dir) = &frames
            {
                write_png(&dir.join(format!("ledge-{index:03}.png")), &image);
                println!(
                    "ledge {index} {tick} {} {}",
                    bed.tissues.len(),
                    bed.moss.as_ref().unwrap().surfaces.len()
                );
            }
            let green = image
                .as_slice()
                .iter()
                .filter(|p| p.r < 55 && p.g > 90 && p.b > 80)
                .count();
            assert!(
                green > 300,
                "{green} moss pixels at {tick} for player {player}"
            );
        }
        assert_eq!(state.grass_observation().unwrap(), bed);
        #[cfg(feature = "plant-qualification")]
        if tick == 1800 {
            state.queue_qualification_cut().unwrap();
        }
    }
}

/// Export a synchronized comparison of one ledge across the four presets.
#[test]
#[ignore = "renders three minutes per climate for manual comparison"]
fn climate_comparison_on_the_same_ledge() {
    use engine_common::MatchClimate;
    let Some(dir) = std::env::var_os("SPACEWARS_CLIMATE_FRAMES").map(std::path::PathBuf::from)
    else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    for climate in MatchClimate::CHOICES.into_iter().skip(1) {
        let mut state = SurfaceSortieScenario::init_material_match(7);
        state.enable_seeded_atmospheres(7);
        state.enable_seeded_planet_water(7);
        state.enable_match_plants_with_climate(climate);
        let origin = state.grass_observation().unwrap();
        let root = &origin.tissues[0];
        for second in 0..=180 {
            if second != 0 {
                for _ in 0..60 {
                    SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
                }
            }
            let bed = state.grass_observation().unwrap();
            // Follow the soil even after the original plant dies.
            let center = bed.position + bed.up;
            let camera = Camera2::with_rotation(
                RenderPoint::new(center.x, center.y),
                6.2,
                Camera2::rotation_for_up(bed.up.x, bed.up.y),
            );
            let view = Some(RenderPoint::new(640., 340.));
            let frame = SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, view);
            let image = raster(&frame, Viewport::new(640., 340.));
            write_png(&dir.join(format!("{climate:?}-{second:03}.png")), &image);
            let living = bed
                .tissues
                .iter()
                .filter(|t| t.support == root.support && t.health > 0)
                .count();
            let site = bed.habitat.iter().find(|s| s.tissue == root.id);
            let conditions = site.map_or(String::new(), |s| {
                format!("{} {}", s.temperature_c, s.water)
            });
            println!("climate {climate:?} {second} {living} {conditions}");
        }
    }
}

/// Keep the camera on the same rotating crater after the original moss dies.
#[cfg(feature = "plant-qualification")]
#[test]
fn shoreline_comparison() {
    use engine_core::plants::Role;
    use scenario_spacewars::surface_sortie::grass::qualification::shoreline_pair;
    let frames = std::env::var_os("SPACEWARS_SHORE_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    for (label, mut state) in ["lake", "dry"].into_iter().zip(shoreline_pair()) {
        let center = state
            .planet_terrain(0)
            .unwrap()
            .cell_center(engine_terrain::CellCoord::new(78, 115));
        let start = state.tick();
        // Slow down the first splash, then sample growth and the night.
        let ticks = (0..=120)
            .step_by(2)
            .chain((135..=2520).step_by(15))
            .chain((2580..=10800).step_by(60));
        for (i, tick) in ticks.enumerate() {
            let checkpoint = tick == 27 * 60;
            if frames.is_none() && !checkpoint {
                continue;
            }
            for _ in state.tick()..start + tick {
                SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
            }
            assert_eq!(state.tick(), start + tick);
            let planet = state.planets()[0];
            let p = planet.position + center.rotate_radians(planet.wrapper_angle);
            let up = engine_core::Vec2::new(0., 1.).rotate_radians(planet.wrapper_angle);
            let camera = Camera2::with_rotation(
                RenderPoint::new(p.x, p.y),
                10.2,
                Camera2::rotation_for_up(up.x, up.y),
            );
            let view = Some(RenderPoint::new(660., 384.));
            let frame = SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, view);
            let image = raster(&frame, Viewport::new(660., 384.));
            if checkpoint {
                // A coarse water column used to leave sky under the pool
                // and paint a bright rim across the rock on the right.
                let blue = |x: usize, y: usize| image.as_slice()[y * 660 + x].b > 175;
                for x in 220..260 {
                    assert!(
                        (210..295).all(|y| blue(x, y) == (label == "lake")),
                        "{label} floor at {x}"
                    );
                }
                for x in 540..565 {
                    assert!(!(240..270).any(|y| blue(x, y)), "{label} bank at {x}");
                }
            }
            let Some(dir) = &frames else { break };
            write_png(&dir.join(format!("{label}-{i:03}.png")), &image);
            let living = state
                .grass_observation()
                .unwrap()
                .tissues
                .iter()
                .filter(|t| {
                    t.role == Role::Moss && t.health > 0 && t.pose.position.distance_to(p) < 8.
                })
                .count();
            println!("shore {label} {i} {tick} {living}");
        }
    }
}
