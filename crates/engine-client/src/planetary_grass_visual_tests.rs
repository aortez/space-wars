//! Follow the actual terrain through the client’s rotating surface camera.
use crate::{
    render::Viewport,
    thruster_visual_tests::{raster, write_png},
};
use engine_common::{Camera2, RenderFrame, RenderPoint, RenderPrimitive, Scenario};
use scenario_spacewars::surface_sortie::{SurfaceSortieScenario, SurfaceSortieState};
use std::time::Duration;

fn orient(frame: &mut RenderFrame, up: engine_core::Vec2) {
    frame.camera.rotation = Camera2::rotation_for_up(up.x, up.y);
}

fn close_up(state: &SurfaceSortieState) -> RenderFrame {
    let p = state.grass_observation().unwrap().position;
    let camera = Camera2::new(RenderPoint::new(p.x, p.y), 5.4);
    SurfaceSortieScenario::player_frame_with_camera(state, 0, camera, None)
}

#[test]
fn planetary_grass_tracks_the_rotating_bed_and_releases_excavated_shoots() {
    let output = std::env::var_os("SPACEWARS_GRASS_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut state = SurfaceSortieScenario::init_grass_fixture(1, None).unwrap();
    let frames = std::env::var_os("SPACEWARS_GRASS_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut green = vec![];
    for (name, tick) in [
        ("seed", 0),
        ("sprout", 60),
        ("spread", 960),
        ("grown", 1800),
        ("cut", 1801),
    ] {
        if name == "cut" {
            state.cut_grass_bed().unwrap();
        }
        while state.tick() < tick {
            if let Some(dir) = &frames
                && state.tick().is_multiple_of(6)
            {
                let mut frame = close_up(&state);
                orient(&mut frame, -engine_core::Vec2::Y);
                write_png(
                    &dir.join(format!("{:03}.png", state.tick() / 6)),
                    &raster(&frame, Viewport::new(960., 540.)),
                );
            }
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let bed = state.grass_observation().unwrap();
        let mut frame = close_up(&state);
        let count = |frame: &RenderFrame| {
            let image = raster(frame, Viewport::new(960., 540.));
            let blades = image
                .as_slice()
                .iter()
                .filter(|p| p.g > 135 && p.g > p.r && p.b < 100)
                .count();
            (image, blades)
        };
        let (_, normal) = count(&frame);
        orient(&mut frame, -engine_core::Vec2::Y);
        let (image, rotated) = count(&frame);
        assert!(
            normal.abs_diff(rotated) < 150,
            "{name}: {normal} vs {rotated}"
        );
        assert_eq!(bed, state.grass_observation().unwrap());
        green.push(rotated);
        if let Some(dir) = &output {
            write_png(&dir.join(format!("{name}.png")), &image);
        }
    }
    assert_eq!(green[0], 0);
    assert!(green[..4].windows(2).all(|p| p[0] < p[1]), "{green:?}");
    assert!(green[4].abs_diff(green[3]) < 200, "{green:?}");
    let cut = state.grass_observation().unwrap();
    assert_eq!(
        cut.tissues
            .iter()
            .filter(|t| t.support.is_none() && t.role == engine_core::plants::Role::Shoot)
            .count(),
        3
    );
}

#[test]
fn grass_color_tracks_the_same_sunlight_as_growth() {
    let frames = std::env::var_os("SPACEWARS_SUN_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut state = SurfaceSortieScenario::init_grass_fixture(7, None).unwrap();
    let mut seen = Vec::new();
    for tick in 1..=126 * 60 {
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let checkpoint = matches!(tick, 1200 | 3600 | 7560);
        if !checkpoint && (frames.is_none() || tick % 20 != 0) {
            continue;
        }
        let bed = state.grass_observation().unwrap();
        let mut detail = close_up(&state);
        orient(&mut detail, bed.up);
        let image = raster(&detail, Viewport::new(756., 450.));
        if checkpoint {
            let bright = image
                .as_slice()
                .iter()
                .any(|p| p.g > 150 && p.g > p.r && p.b < 100);
            assert_eq!(bright, bed.energy > 0);
            seen.push(bright);
        }
        if let Some(dir) = &frames {
            let index = tick / 20;
            write_png(&dir.join(format!("bed-{index:03}.png")), &image);
            // Show the same step at orbital scale. The ring marks the actual bed.
            let sun = state.solar_hazard().unwrap().position;
            let camera = Camera2::new(RenderPoint::new(sun.x, sun.y), 600.);
            let mut wide = SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, None);
            for (layer, center, radius, color, width) in [
                (
                    -25,
                    camera.center,
                    state.planets()[0].orbit_radius,
                    engine_common::RenderColor::rgb(0.13, 0.21, 0.29),
                    1.,
                ),
                (
                    15,
                    detail.camera.center,
                    14.,
                    engine_common::RenderColor::rgb(0.5, 0.96, 0.71),
                    2.,
                ),
            ] {
                wide.push_primitive(
                    layer,
                    RenderPrimitive::Circle(engine_common::RenderCircle {
                        center,
                        radius,
                        fill: None,
                        stroke: Some(engine_common::Stroke::new(color, width)),
                    }),
                );
            }
            write_png(
                &dir.join(format!("orbit-{index:03}.png")),
                &raster(&wide, Viewport::new(450., 450.)),
            );
            let samples = bed.sunlight.as_ref().map_or(&[][..], |s| &s.samples[..]);
            println!(
                "frame {index} {} {} {} {}",
                samples.iter().filter(|s| s.intensity > 0).count(),
                samples.len(),
                bed.energy,
                bed.tissues.iter().map(|t| t.health).min().unwrap()
            );
        }
    }
    assert_eq!(seen, [true, false, true]);
}

#[test]
fn split_bed_keeps_the_rooted_banks_and_withers_the_free_shoot() {
    let frames = std::env::var_os("SPACEWARS_CLIPPING_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut game = SurfaceSortieScenario::init_grass_fixture(1, None).unwrap();
    let step = |s: &mut SurfaceSortieState| {
        SurfaceSortieScenario::step(s, &[], Duration::from_nanos(16_666_667));
    };
    for _ in 0..1800 {
        step(&mut game);
    }
    let mut views = Vec::new();
    let mut index = 0;
    for tick in 0..=190 * 60 {
        if tick == 1 {
            game.split_grass_bed().unwrap();
        }
        if tick != 0 {
            step(&mut game);
        }
        let snapshot = matches!(tick, 0 | 60 | 7200 | 11400);
        if !snapshot && (frames.is_none() || (tick > 120 && tick % 30 != 0)) {
            continue;
        }
        let o = game.grass_observation().unwrap();
        let p = o.position - o.up * 0.55;
        let camera = Camera2::new(RenderPoint::new(p.x, p.y), 5.4);
        let mut frame = SurfaceSortieScenario::player_frame_with_camera(&game, 0, camera, None);
        orient(&mut frame, o.up);
        let image = raster(&frame, Viewport::new(960., 540.));
        if snapshot {
            views.push((o.contacts, o.clippings, o.retired));
            assert_eq!(o, game.grass_observation().unwrap());
        }
        if let Some(dir) = &frames {
            let health = o
                .tissues
                .iter()
                .filter(|t| t.support.is_none())
                .map(|t| t.health)
                .min()
                .unwrap_or(0);
            write_png(&dir.join(format!("split-{index:03}.png")), &image);
            println!(
                "split {index} {tick} {} {} {} {} {health}",
                o.contacts, o.clippings, o.landed, o.retired
            );
            index += 1;
        }
    }
    assert_eq!(views[0], (7, 0, 0));
    assert_eq!(views[1].0, 6);
    assert!(views[1].1 > 0 && views[2].1 > 0);
    assert_eq!(views[3].1, 0);
    assert!(views[3].2 > 0 && views[3].0 >= 6);
}

#[test]
fn a_tank_crosses_the_bed_and_only_clear_ground_regrows() {
    use engine_core::plants::Role;
    use scenario_spacewars::tanks::TankCommand;
    let frames = std::env::var_os("SPACEWARS_GRASS_DRIVE_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut game = SurfaceSortieScenario::init_grass_fixture(1, None).unwrap();
    let step = |game: &mut SurfaceSortieState| {
        SurfaceSortieScenario::step(game, &[], Duration::from_nanos(16_666_667));
    };
    for _ in 0..1800 {
        step(&mut game);
    }
    let tank = game.place_grass_tank(-5.).unwrap();
    let mut index = 0;
    let mut stages = Vec::new();
    let mut paid = 0;
    for tick in 0..=900 {
        if tick > 0 {
            let driving = (61..=260).contains(&tick);
            assert!(game.command_grass_tank(
                tank,
                TankCommand {
                    drive: if driving { 1. } else { 0. },
                    brake: !driving,
                    ..Default::default()
                }
            ));
            step(&mut game);
        }
        if tick > 300 && tick % 60 == 0 {
            paid += game.grass_observation().unwrap().growth[2];
        }
        let snapshot = matches!(tick, 60 | 300 | 900);
        if !snapshot && (frames.is_none() || (tick > 300 && tick % 4 != 0)) {
            continue;
        }
        let o = game.grass_observation().unwrap();
        let shoots = o
            .tissues
            .iter()
            .filter(|t| t.role == Role::Shoot && t.health > 0)
            .count();
        let p = o.position + o.up * 1.15;
        let camera = Camera2::new(RenderPoint::new(p.x, p.y), 8.6);
        let mut frame = SurfaceSortieScenario::player_frame_with_camera(&game, 0, camera, None);
        orient(&mut frame, o.up);
        let image = raster(&frame, Viewport::new(960., 540.));
        if snapshot {
            stages.push((shoots, o.contacts, o.damage.failures));
            assert_eq!(o, game.grass_observation().unwrap());
        }
        if let Some(dir) = &frames {
            write_png(&dir.join(format!("drive-{index:03}.png")), &image);
            println!(
                "drive {index} {tick} {shoots} {} {} {paid}",
                o.contacts, o.damage.failures
            );
            index += 1;
        }
    }
    assert_eq!(stages[0], (7, 7, 0));
    assert_eq!(stages[1], (0, 7, 7));
    assert!((1..7).contains(&stages[2].0) && stages[2].1 == 7 && paid > 0);
}

#[test]
fn planted_match_shares_shoot_geometry_across_players_and_render_paths() {
    let output = std::env::var_os("SPACEWARS_GRASS_ARTIFACTS").map(std::path::PathBuf::from);
    let mut state = SurfaceSortieScenario::init_material_match(7);
    state.enable_seeded_atmospheres(7);
    state.enable_seeded_planet_water(7);
    state.enable_match_plants();
    let frames = std::env::var_os("SPACEWARS_MATCH_GRASS_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let support = state.grass_observation().unwrap().tissues[0].support;
    let mut pool = engine_common::RenderPointPool::new(1 << 20);
    let view = Some(RenderPoint::new(960., 540.));
    let viewport = Viewport::new(960., 540.);
    let end = if frames.is_some() { 90 * 60 } else { 30 * 60 };
    for tick in 0..=end {
        if tick > 0 {
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let checkpoint = matches!(tick, 0 | 1800);
        if !checkpoint && (frames.is_none() || tick % 12 != 0) {
            continue;
        }
        let bed = state.grass_observation().unwrap();
        let p = bed.position;
        let camera = Camera2::with_rotation(
            RenderPoint::new(p.x, p.y),
            5.4,
            Camera2::rotation_for_up(bed.up.x, bed.up.y),
        );
        if let Some(dir) = &frames {
            let frame = SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, view);
            write_png(
                &dir.join(format!("{:03}.png", tick / 12)),
                &raster(&frame, viewport),
            );
            let mut shoots = 0;
            let mut shaded = 0;
            for t in bed.tissues.iter().filter(|t| {
                t.support == support && t.role == engine_core::plants::Role::Shoot && t.health > 0
            }) {
                shoots += 1;
                shaded += usize::from(t.shade_seconds > 0);
            }
            println!("match-grass {tick} {shoots} {shaded}");
        }
        if !checkpoint {
            continue;
        }
        let name = if tick == 0 { "initial" } else { "spread" };
        for player in 0..2 {
            let frame =
                SurfaceSortieScenario::player_frame_with_camera(&state, player, camera, view);
            let mut retained = SurfaceSortieScenario::player_frame_deferred(
                &state, player, camera, view, &mut pool,
            );
            retained.materialize_retained_groups();
            assert!(frame.layers == retained.layers, "player {player} at {tick}");
            let image = raster(&frame, viewport);
            if let Some(dir) = &output {
                std::fs::create_dir_all(dir).unwrap();
                write_png(&dir.join(format!("match-{name}-{player}.png")), &image);
            }
            if tick == 0 {
                let green = image
                    .as_slice()
                    .iter()
                    .filter(|p| p.g > 135 && p.g > p.r && p.b < 100)
                    .count();
                assert!(green > 250, "only {green} green pixels");
            }
        }
        assert_eq!(Some(bed), state.grass_observation());
    }
}

/// A landed player's camera can miss the cut on the far side of its planet.
/// Follow an intact adjacent root so the same framing survives the edit.
#[cfg(feature = "plant-qualification")]
#[test]
fn dense_match_cut_is_visible_in_both_camera_paths() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    state.enable_dirt_mode(engine_common::DirtMode::Angular);
    state.enable_match_plants();
    let output = std::env::var_os("SPACEWARS_GRASS_ARTIFACTS").map(std::path::PathBuf::from);
    let mut pool = engine_common::RenderPointPool::new(1 << 20);
    let root = state
        .grass_observation()
        .unwrap()
        .tissues
        .iter()
        .find(|t| t.role == engine_core::plants::Role::Root && t.cell == [37, 3])
        .unwrap()
        .id;
    for tick in [1800, 1801, 1830, 1920] {
        while state.tick() < tick {
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let bed = state.grass_observation().unwrap();
        let anchor = bed.tissues.iter().find(|t| t.id == root).unwrap().pose;
        let p = anchor.position + anchor.up * 1.5;
        let camera = Camera2::with_rotation(
            RenderPoint::new(p.x, p.y),
            6.8,
            Camera2::rotation_for_up(anchor.up.x, anchor.up.y),
        );
        for (player, width, height) in [(0, 800., 480.), (1, 1024., 768.)] {
            let view = Some(RenderPoint::new(width, height));
            let frame =
                SurfaceSortieScenario::player_frame_with_camera(&state, player, camera, view);
            let mut retained = SurfaceSortieScenario::player_frame_deferred(
                &state, player, camera, view, &mut pool,
            );
            retained.materialize_retained_groups();
            assert!(frame.layers == retained.layers, "tick {tick} seat {player}");
            let image = raster(&frame, Viewport::new(width, height));
            assert!(
                image
                    .as_slice()
                    .iter()
                    .any(|p| p.g > 135 && p.g > p.r && p.b < 100)
            );
            if let Some(dir) = &output {
                std::fs::create_dir_all(dir).unwrap();
                write_png(&dir.join(format!("cut-{tick}-{player}.png")), &image);
            }
        }
        assert_eq!(Some(bed), state.grass_observation());
        if tick == 1800 {
            state.queue_qualification_cut().unwrap();
        }
    }
}

#[cfg(feature = "plant-qualification")]
#[test]
fn recovering_clipping_keeps_one_pose_and_clock_in_both_views() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    state.enable_dirt_mode(engine_common::DirtMode::Angular);
    state.enable_match_plants_with_climate(engine_common::MatchClimate::Mild);
    state.queue_recovery_cut().unwrap();
    let frames = std::env::var_os("SPACEWARS_RECOVERY_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut pool = engine_common::RenderPointPool::new(1 << 20);
    for tick in 0..=300 {
        if tick != 0 {
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let checkpoint = matches!(tick, 0 | 65 | 105 | 165 | 180 | 300);
        if !checkpoint && frames.is_none() {
            continue;
        }
        let bed = state.grass_observation().unwrap();
        let pose = |id| bed.tissues.iter().find(|t| t.id == id).unwrap().pose;
        let up = pose(3).up;
        let center = (pose(3).position + pose(1).position) * 0.5 + up * 0.7;
        let camera = Camera2::with_rotation(
            RenderPoint::new(center.x, center.y),
            6.8,
            Camera2::rotation_for_up(up.x, up.y),
        );
        let view = Some(RenderPoint::new(960., 540.));
        for player in 0..=usize::from(checkpoint) {
            let frame =
                SurfaceSortieScenario::player_frame_with_camera(&state, player, camera, view);
            if checkpoint {
                let mut retained = SurfaceSortieScenario::player_frame_deferred(
                    &state, player, camera, view, &mut pool,
                );
                retained.materialize_retained_groups();
                assert!(frame.layers == retained.layers, "step {tick} seat {player}");
            }
            if player == 0
                && let Some(dir) = &frames
            {
                write_png(
                    &dir.join(format!("{tick:03}.png")),
                    &raster(&frame, Viewport::new(960., 540.)),
                );
            }
        }
        if tick == 165 {
            assert!(bed.rooting[0].growth_ms > 0);
        }
        assert_eq!(bed.recovered, u64::from(tick >= 180));
        assert_eq!(Some(bed), state.grass_observation());
    }
}
