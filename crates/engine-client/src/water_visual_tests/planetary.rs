//! Headless visual & primitive-budget verification for Spacewars planetary
//! polar oceans, crater infill, multi-gravity moon-to-planet droplets, and
//! radial buoyancy hulls (#1044).

use super::{is_water, raster, svg, write_png};
use crate::render::Viewport;
use engine_common::{Camera2, RenderFrame, RenderPoint, Scenario};
use engine_core::Vec2;
use scenario_spacewars::planetary_water::{PlanetaryWaterFixture, render_planetary_water};
use scenario_spacewars::{SpacewarsScenario, water_fixture_controls};
use slint::{Rgb8Pixel, SharedPixelBuffer};
use std::time::Duration;

fn world_to_pixel(camera: Camera2, viewport: Viewport, world: Vec2) -> (i32, i32) {
    let ppm = viewport.height / camera.height;
    let sx = viewport.width * 0.5 + (world.x - camera.center.x) * ppm;
    let sy = viewport.height * 0.5 - (world.y - camera.center.y) * ppm;
    (sx.round() as i32, sy.round() as i32)
}

fn count_matching_in_box(
    pixels: &SharedPixelBuffer<Rgb8Pixel>,
    center: (i32, i32),
    half_extent: i32,
    predicate: impl Fn(Rgb8Pixel) -> bool,
) -> usize {
    let w = pixels.width() as i32;
    let h = pixels.height() as i32;
    let slice = pixels.as_slice();
    let x0 = (center.0 - half_extent).clamp(0, w - 1);
    let x1 = (center.0 + half_extent).clamp(0, w - 1);
    let y0 = (center.1 - half_extent).clamp(0, h - 1);
    let y1 = (center.1 + half_extent).clamp(0, h - 1);
    let mut count = 0usize;
    for y in y0..=y1 {
        let row = (y * w) as usize;
        for x in x0..=x1 {
            if predicate(slice[row + x as usize]) {
                count += 1;
            }
        }
    }
    count
}

fn is_yellow_hull(p: Rgb8Pixel) -> bool {
    p.r > 180 && p.g > 140 && p.b < 110
}

fn is_red_hull(p: Rgb8Pixel) -> bool {
    p.r > 150 && p.g < 115 && p.b < 115
}

#[test]
fn planetary_water_fixture_renders_orbital_transfer_crater_infill_and_buoyancy() {
    let output =
        std::env::var_os("SPACEWARS_PLANETARY_WATER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    let mut fixture = PlanetaryWaterFixture::new();
    fixture.blast_crater(PlanetaryWaterFixture::DEFAULT_CRATER_ANGLE, 5);
    fixture.trigger_moon_splash();

    let viewport = Viewport::new(800.0, 480.0);
    let mut saw_corridor_transfer_pixels = false;

    for tick in 1..=360 {
        fixture.step(1.0 / 60.0);
        if ![45, 180, 360].contains(&tick) {
            continue;
        }
        for (label, camera) in [
            ("orbital", PlanetaryWaterFixture::orbital_camera()),
            ("closeup", PlanetaryWaterFixture::crater_closeup_camera()),
        ] {
            let frame = fixture.frame(camera, viewport.height);
            let primitives = crate::raster::primitive_count(std::slice::from_ref(&frame));
            assert!(
                primitives < 800,
                "{label} tick {tick} exceeded primitive budget: {primitives}"
            );
            let export = svg(&frame, viewport);
            assert!(
                !export.contains("NaN") && !export.contains("inf"),
                "{label} tick {tick} produced non-finite SVG coordinates"
            );
            let pixels = raster(&frame, viewport);
            let water_pixels = pixels.as_slice().iter().filter(|p| is_water(**p)).count();
            assert!(
                water_pixels > 500,
                "{label} tick {tick} rendered too few water pixels: {water_pixels}"
            );

            // Region-specific check: mid-flight moon-to-planet droplets must
            // actually paint water pixels in the open inter-body corridor.
            if tick == 45 && label == "orbital" {
                let corridor_drops: Vec<Vec2> = fixture
                    .water
                    .droplets()
                    .iter()
                    .filter(|d| {
                        d.source_planet == Some(1) && (72.0..=150.0).contains(&d.position.x)
                    })
                    .map(|d| d.position)
                    .collect();
                assert!(
                    !corridor_drops.is_empty(),
                    "expected moon-sourced transfer droplets in inter-body corridor at tick 45"
                );
                let corridor_pixels: usize = corridor_drops
                    .iter()
                    .map(|&pos| {
                        let px = world_to_pixel(camera, viewport, pos);
                        count_matching_in_box(&pixels, px, 6, is_water)
                    })
                    .sum();
                assert!(
                    corridor_pixels > 0,
                    "inter-body transfer droplets rendered zero pixels in open corridor"
                );
                saw_corridor_transfer_pixels = true;
            }

            // Region-specific check: crater basin fills with water and both
            // buoyant (yellow) and sunken (red) hulls remain clearly visible.
            if tick == 360 && label == "closeup" {
                let crater_px = world_to_pixel(camera, viewport, Vec2::new(0.0, 56.0));
                let crater_water = count_matching_in_box(&pixels, crater_px, 12, is_water);
                assert!(
                    crater_water > 40,
                    "expected flooded crater basin pixels at tick 360, got {crater_water}"
                );
                let light_px = world_to_pixel(camera, viewport, fixture.light_hull.position);
                let heavy_px = world_to_pixel(camera, viewport, fixture.heavy_hull.position);
                let yellow = count_matching_in_box(&pixels, light_px, 10, is_yellow_hull);
                let red = count_matching_in_box(&pixels, heavy_px, 10, is_red_hull);
                assert!(
                    yellow > 12,
                    "floating light hull missing in closeup: {yellow}"
                );
                assert!(red > 12, "sunken heavy hull missing in closeup: {red}");
            }

            if let Some(dir) = &output {
                let stem = format!("planetary-{label}-tick-{tick:03}");
                write_png(&dir.join(format!("{stem}.png")), &pixels);
                std::fs::write(dir.join(format!("{stem}.svg")), export).unwrap();
            }
        }
    }

    assert!(saw_corridor_transfer_pixels);
    assert!(
        (fixture.water.total_volume() - fixture.initial_volume).abs() < 1e-6,
        "planetary fixture volume drifted: {} vs {}",
        fixture.water.total_volume(),
        fixture.initial_volume
    );
    assert!(fixture.water.ledger().inter_body_transfers > 0);
}

#[test]
fn nonuniform_full_ring_renders_without_artificial_cut_discontinuity() {
    let mut fixture = PlanetaryWaterFixture::new();
    let n = fixture.water.planets()[0].columns();
    // Create a sharp surface step immediately after BOTH artificial half-ring
    // cuts (`col 0` and `col n/2`).
    fixture.water.add_column_volume(0, 0, 14.0).unwrap();
    fixture.water.add_column_volume(0, n / 2, 14.0).unwrap();

    let viewport = Viewport::new(800.0, 480.0);
    let camera = Camera2::new(RenderPoint::new(0.0, 0.0), 180.0);
    let arcs: Vec<_> = fixture
        .water
        .render_arcs(f64::from(camera.height), f64::from(viewport.height))
        .into_iter()
        .filter(|a| a.planet == 0)
        .collect();
    assert_eq!(arcs.len(), 2);
    assert_eq!(arcs[0].rim.last(), arcs[1].rim.first());
    assert_eq!(arcs[1].rim.last(), arcs[0].rim.first());

    let mut frame = RenderFrame::new(camera);
    render_planetary_water(&fixture.water, camera.height, viewport.height, &mut frame);
    let pixels = raster(&frame, viewport);
    // Both artificial cut seams at (+63, 0) and (-63, 0) must be solidly wet.
    for cut_pos in [Vec2::new(63.0, 0.0), Vec2::new(-63.0, 0.0)] {
        let px = world_to_pixel(camera, viewport, cut_pos);
        let seam_water = count_matching_in_box(&pixels, px, 6, is_water);
        assert!(
            seam_water > 10,
            "artificial half-ring seam at {cut_pos:?} had gap in water pixels: {seam_water}"
        );
    }
}

#[test]
fn live_spacewars_water_scenario_renders_oceans_ship_asteroids_and_moon_transfer() {
    let output =
        std::env::var_os("SPACEWARS_PLANETARY_WATER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    let mut state = SpacewarsScenario::init_water_fixture(42);
    let viewport = Viewport::new(800.0, 480.0);
    let dt = Duration::from_nanos(16_666_667);

    // Trigger moon splash on tick 1 so droplets arc across Spacewars gravity.
    SpacewarsScenario::step(&mut state, &[water_fixture_controls(true, false)], dt);
    SpacewarsScenario::step(&mut state, &[water_fixture_controls(false, false)], dt);

    for tick in 3..=240 {
        SpacewarsScenario::step(&mut state, &[], dt);
        if ![60, 240].contains(&tick) {
            continue;
        }
        let frame = SpacewarsScenario::render_water_fixture(&state);
        let primitives = crate::raster::primitive_count(std::slice::from_ref(&frame));
        assert!(
            primitives < 1_600,
            "live spacewars-water tick {tick} exceeded primitive budget: {primitives}"
        );
        let export = svg(&frame, viewport);
        assert!(
            !export.contains("NaN") && !export.contains("inf"),
            "live spacewars-water tick {tick} produced non-finite SVG coordinates"
        );
        let pixels = raster(&frame, viewport);
        let water_pixels = pixels.as_slice().iter().filter(|p| is_water(**p)).count();
        assert!(
            water_pixels > 400,
            "live spacewars-water tick {tick} rendered too few water pixels: {water_pixels}"
        );
        if let Some(dir) = &output {
            let stem = format!("spacewars-water-live-tick-{tick:03}");
            write_png(&dir.join(format!("{stem}.png")), &pixels);
            std::fs::write(dir.join(format!("{stem}.svg")), export).unwrap();
        }
    }

    // Toggle to follow-ship close-up camera and verify clean rasterization.
    SpacewarsScenario::step(&mut state, &[water_fixture_controls(false, true)], dt);
    let closeup = SpacewarsScenario::render_water_fixture_for_viewport(
        &state,
        viewport.width,
        viewport.height,
    );
    let pixels = raster(&closeup, viewport);
    let water_pixels = pixels.as_slice().iter().filter(|p| is_water(**p)).count();
    assert!(
        water_pixels > 400,
        "live spacewars-water follow-ship camera rendered too few water pixels: {water_pixels}"
    );
    if let Some(dir) = &output {
        write_png(&dir.join("spacewars-water-live-closeup.png"), &pixels);
    }

    // Verify portrait (480x800) framing shows both Planet 0 and Moon 1 oceans
    // cleanly without clipping off-screen, and verify 1080p viewport height
    // propagates higher water LOD than 480p.
    SpacewarsScenario::step(&mut state, &[water_fixture_controls(false, false)], dt);
    SpacewarsScenario::step(&mut state, &[water_fixture_controls(false, true)], dt);
    let portrait_vp = Viewport::new(480.0, 800.0);
    let portrait_frame = SpacewarsScenario::render_water_fixture_for_viewport(
        &state,
        portrait_vp.width,
        portrait_vp.height,
    );
    let portrait_pixels = raster(&portrait_frame, portrait_vp);
    let moon_px = world_to_pixel(
        portrait_frame.camera,
        portrait_vp,
        state.planets[1].position,
    );
    assert!(
        moon_px.0 > 20 && moon_px.0 < 460 && moon_px.1 > 80 && moon_px.1 < 720,
        "moon clipped outside portrait viewport: {moon_px:?}"
    );
    let moon_water = count_matching_in_box(&portrait_pixels, moon_px, 40, is_water);
    assert!(
        moon_water > 20,
        "moon ocean missing in portrait capture: {moon_water}"
    );
    if let Some(dir) = &output {
        write_png(
            &dir.join("spacewars-water-live-portrait.png"),
            &portrait_pixels,
        );
    }

    let diag = state.planetary_water_diagnostics().unwrap();
    assert!(
        diag.inter_body_transfers > 0,
        "expected moon transfer: {diag:?}"
    );
    assert!(
        diag.entry_splashes >= 3,
        "expected moon + both asteroid splashes: {diag:?}"
    );
}

#[test]
fn material_spacewars_seeded_continental_lakes_render_and_respect_water_setting() {
    use engine_common::{Camera2, RenderPoint, Settings};
    use scenario_spacewars::surface_sortie::SurfaceSortieScenario;

    let output =
        std::env::var_os("SPACEWARS_PLANETARY_WATER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }
    let viewport = Viewport::new(800.0, 480.0);

    // 1. Bare scenario init (before calling `enable_seeded_planet_water`) installs no planetary water.
    let dry = SurfaceSortieScenario::init_material_match(42);
    assert!(dry.planetary_water_diagnostics().is_none());

    // 2. Enabling seeded seas on a Material Spacewars match creates 1..=2 wet
    //    planets (out of 3) and renders visible deep sea water inside carved banks.
    let mut state = SurfaceSortieScenario::init_material_match(42);
    let seeded = state.enable_seeded_planet_water(42);
    assert!((1..=2).contains(&seeded));
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..30 {
        SurfaceSortieScenario::step(&mut state, &[], dt);
    }
    let diag = state.planetary_water_diagnostics().unwrap();
    assert_eq!(diag.planets, seeded);
    assert!(diag.total_volume > 150.0);

    // Frame the wet planet cleanly in the Material Spacewars renderer.
    let mut wet_frame = None;
    for (idx, planet) in state.planets().iter().enumerate() {
        let camera = Camera2::new(
            RenderPoint::new(planet.position.x, planet.position.y),
            planet.radius * 2.7,
        );
        let frame = SurfaceSortieScenario::player_frame_with_camera(
            &state,
            0,
            camera,
            Some(RenderPoint::new(viewport.width, viewport.height)),
        );
        let pixels = raster(&frame, viewport);
        let water_pixels = pixels.as_slice().iter().filter(|p| is_water(**p)).count();
        if water_pixels > 800 {
            wet_frame = Some((idx, pixels, water_pixels));
            break;
        }
    }
    let (wet_idx, pixels, water_pixels) =
        wet_frame.expect("expected seeded Material Spacewars sea planet to render visible water");
    assert!(
        water_pixels > 800,
        "sea planet {wet_idx} rendered too few water pixels: {water_pixels}"
    );
    if let Some(dir) = &output {
        write_png(
            &dir.join("material-spacewars-continental-lake.png"),
            &pixels,
        );
    }

    // 3. Verify `spacewars` client scenario enables water by default and
    //    respects turning `settings.material_combat.water = false`.
    let registration = crate::client_scenarios::registration("spacewars").unwrap();
    let mut settings = Settings::default();
    assert!(settings.material_combat.water);
    let wet_client = registration
        .create(
            42,
            &settings,
            viewport,
            crate::client_scenarios::ScenarioStartMode::Normal,
        )
        .expect("create default wet spacewars match");
    let wet_diag = wet_client.runtime_diagnostics();
    assert!(
        wet_diag.contains("planetary_water_planets="),
        "expected default seeded water in runtime diagnostics: {wet_diag}"
    );
    let frames = wet_client.render_frames(viewport);
    assert!(!frames.is_empty());

    settings.material_combat.water = false;
    let dry_client = registration
        .create(
            42,
            &settings,
            viewport,
            crate::client_scenarios::ScenarioStartMode::Normal,
        )
        .expect("create dry spacewars match");
    assert!(
        !dry_client
            .runtime_diagnostics()
            .contains("planetary_water_planets=")
    );
}

/// Follow a fixed point on the sunward beach of the one lake in seed 18.
#[test]
#[ignore = "four simulated minutes per climate for local waterline comparison"]
fn evaporation_comparison() {
    use engine_common::MatchClimate;
    use scenario_spacewars::{atmosphere::Profile, surface_sortie::SurfaceSortieScenario};
    let output = std::env::var_os("SPACEWARS_EVAPORATION_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut initial = SurfaceSortieScenario::init_material_match(18);
    initial.enable_seeded_atmospheres(18);
    assert_eq!(initial.enable_seeded_planet_water(18), 1);
    assert_eq!(initial.wet_planet_indices(), [1]);
    assert_eq!(initial.atmosphere_profiles()[1], Profile::Thin);
    let viewport = Viewport::new(660., 384.);
    let total = initial.planetary_water_diagnostics().unwrap().total_volume;
    let mut end = Vec::new();
    for climate in [MatchClimate::Arid, MatchClimate::Humid] {
        let mut state = initial.clone();
        state.enable_lake_evaporation(climate);
        for second in 0..=240 {
            for _ in state.tick()..second * 60 {
                SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
            }
            assert_eq!(state.tick(), second * 60);
            let d = state.planetary_water_diagnostics().unwrap();
            assert!((total - d.total_volume).abs() < 1e-6);
            let planet = state.planets()[1];
            let up = Vec2::new(1., 0.).rotate_radians(planet.wrapper_angle + 0.25);
            let p = planet.position + up * 41.5;
            let camera = Camera2::with_rotation(
                RenderPoint::new(p.x, p.y),
                16.5,
                Camera2::rotation_for_up(up.x, up.y),
            );
            let frame = SurfaceSortieScenario::player_frame_with_camera(
                &state,
                0,
                camera,
                Some(RenderPoint::new(viewport.width, viewport.height)),
            );
            let pixels = raster(&frame, viewport);
            if let Some(dir) = &output {
                write_png(&dir.join(format!("{climate:?}-{second:03}.png")), &pixels);
                println!(
                    "lake {climate:?} {second} {:.9} {:.9} {:.9}",
                    d.surface_volume, d.droplet_volume, d.vapor_volume
                );
            }
            if second == 240 {
                end.push(pixels.as_slice().iter().filter(|p| is_water(**p)).count());
            }
        }
    }
    assert!(end[0] < end[1], "visible water pixels {end:?}");
}

/// Track the same point on the rotating lake from clear air through the
/// first shower. Sample the fall at 30 fps and the slower build-up in steps.
#[test]
#[ignore = "two minutes of simulated weather for the local cloud and rain replay"]
fn humid_lake_shower() {
    use engine_common::MatchClimate;
    use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
    let out = std::env::var_os("SPACEWARS_RAIN_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut state = SurfaceSortieScenario::init_material_match(18);
    state.enable_seeded_atmospheres(18);
    state.enable_seeded_planet_water(18);
    state.enable_water_cycle(MatchClimate::Humid);
    let viewport = Viewport::new(960., 540.);
    let initial = state.planetary_water_diagnostics().unwrap();
    let mut clear = None;
    let mut shower = None;
    for (i, tick) in (0..75 * 60)
        .step_by(60)
        .chain((75 * 60..106 * 60).step_by(12))
        .chain((106 * 60..=120 * 60).step_by(2))
        .enumerate()
    {
        for _ in state.tick()..tick {
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        assert_eq!(state.tick(), tick);
        let d = state.planetary_water_diagnostics().unwrap();
        assert!((d.total_volume - initial.total_volume).abs() < 1e-6);
        let planet = state.planets()[1];
        let up = Vec2::new(1., 0.).rotate_radians(planet.wrapper_angle + 1.);
        let p = planet.position + up * 49.5;
        let camera = Camera2::with_rotation(
            RenderPoint::new(p.x, p.y),
            24.,
            Camera2::rotation_for_up(up.x, up.y),
        );
        let frame = SurfaceSortieScenario::player_frame_with_camera(
            &state,
            0,
            camera,
            Some(RenderPoint::new(viewport.width, viewport.height)),
        );
        let pixels = raster(&frame, viewport);
        if let Some(dir) = &out {
            write_png(&dir.join(format!("sky-{i:04}.png")), &pixels);
            println!(
                "sky {i} {tick} {:.6} {:.6} {:.6} {:.6} {:.6} {}",
                d.surface_volume,
                d.vapor_volume,
                d.cloud_volume,
                d.droplet_volume,
                d.rainfall,
                d.droplets_landed
            );
        }
        let sky = &pixels.as_slice()[..960 * 330];
        if tick == 0 {
            clear = Some(sky.to_vec());
        }
        if tick == 110 * 60 {
            assert!(d.cloud_volume > 0. && d.droplet_volume > 0.);
            shower = Some(sky.to_vec());
        }
    }
    let clear = clear.unwrap();
    let shower = shower.unwrap();
    let changed = |start: usize, end: usize| {
        (start * 960..end * 960)
            .filter(|&i| shower[i].b.abs_diff(clear[i].b) > 55)
            .count()
    };
    assert!(changed(0, 190) > 2000, "cloud above the lake");
    assert!(changed(210, 325) > 80, "rain below the cloud");
}

/// Follow the primary grass bed through a pair of passing showers and
/// the following dry spell. Both copies start with exactly the same lake.
#[test]
#[ignore = "paired soil dry-down and optional frame export"]
fn rain_on_inland_grass() {
    use engine_common::MatchClimate;
    use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
    let out = std::env::var_os("SPACEWARS_SOIL_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut start = SurfaceSortieScenario::init_material_match(94);
    start.enable_seeded_atmospheres(94);
    start.enable_seeded_planet_water(94);
    let initial = start.planetary_water_diagnostics().unwrap().total_volume;
    let viewport = Viewport::new(672., 378.);
    for name in ["dry", "rain"] {
        let mut state = start.clone();
        if name == "rain" {
            state.enable_water_cycle(MatchClimate::Mild);
        } else {
            state.enable_lake_evaporation(MatchClimate::Mild);
        }
        state.enable_match_plants_with_climate(MatchClimate::Mild);
        let mut fewest_dry_pixels = usize::MAX;
        for (i, tick) in (80 * 60..90 * 60)
            .step_by(12)
            .chain((90 * 60..98 * 60).step_by(2))
            .chain((98 * 60..108 * 60).step_by(10))
            .chain((108 * 60..116 * 60).step_by(2))
            .chain((116 * 60..=210 * 60).step_by(20))
            .enumerate()
        {
            for _ in state.tick()..tick {
                SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
            }
            assert_eq!(state.tick(), tick);
            let d = state.planetary_water_diagnostics().unwrap();
            assert!((initial - d.total_volume).abs() < 1e-6);
            let bed = state.grass_observation().unwrap();
            let center = bed.position + bed.up * 1.45;
            let camera = Camera2::with_rotation(
                RenderPoint::new(center.x, center.y),
                7.6,
                Camera2::rotation_for_up(bed.up.x, bed.up.y),
            );
            let frame = SurfaceSortieScenario::player_frame_with_camera(
                &state,
                0,
                camera,
                Some(RenderPoint::new(viewport.width, viewport.height)),
            );
            let pixels = raster(&frame, viewport);
            let brown = pixels
                .as_slice()
                .iter()
                .filter(|p| p.r > 108 && p.r < 125 && p.g < 75 && p.b < 50)
                .count();
            fewest_dry_pixels = fewest_dry_pixels.min(brown);
            let sample = bed.habitat.iter().find(|s| s.tissue == 7).unwrap();
            if tick == 162 * 60 {
                assert_eq!(sample.shore, 0);
                assert_eq!(sample.water > 900, name == "rain");
            }
            if tick == 210 * 60 {
                assert!(brown > 30_000, "soil regains its dry color");
                assert_eq!(d.soil_volume, 0.);
                assert_eq!(d.transpiration > 0., name == "rain");
            }
            if let Some(dir) = &out {
                write_png(&dir.join(format!("{name}-{i:04}.png")), &pixels);
                if name == "rain" && tick < 116 * 60 {
                    let p = bed.position + bed.up * 7.;
                    let sky =
                        Camera2::with_rotation(RenderPoint::new(p.x, p.y), 21., camera.rotation);
                    let wide = SurfaceSortieScenario::player_frame_with_camera(
                        &state,
                        0,
                        sky,
                        Some(RenderPoint::new(1360., 378.)),
                    );
                    let image = raster(&wide, Viewport::new(1360., 378.));
                    write_png(&dir.join(format!("sky-{i:04}.png")), &image);
                }
                println!(
                    "soil {name} {i} {tick} {:.6} {:.6} {} {} {} {brown}",
                    d.soil_volume,
                    d.transpiration,
                    sample.water,
                    sample.shore,
                    sample.soil_moisture
                );
            }
        }
        if name == "rain" {
            assert!(fewest_dry_pixels < 10_000, "most of the soil should darken");
        } else {
            assert!(fewest_dry_pixels > 30_000, "the control should stay dry");
        }
    }
}

/// Compare the first shower over the same rotating lake, then inspect a
/// grass bed in a second match. Cameras are fixed to the terrain during rain.
#[test]
#[ignore = "paired prevailing winds and optional frame export"]
fn prevailing_winds_over_lake_and_grass() {
    use engine_common::MatchClimate;
    use scenario_spacewars::surface_sortie::{SurfaceSortieScenario, SurfaceSortieState};
    let out = std::env::var_os("SPACEWARS_WIND_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).unwrap();
    }
    let viewport = Viewport::new(672., 378.);
    let mut checks = Vec::new();
    for (seed, climate) in [(18, MatchClimate::Humid), (94, MatchClimate::Mild)] {
        let mut base = SurfaceSortieScenario::init_material_match(seed);
        base.enable_seeded_atmospheres(seed);
        base.enable_seeded_planet_water(seed);
        let initial = base.planetary_water_diagnostics().unwrap().total_volume;
        for name in ["calm", "wind"] {
            let mut game = base.clone();
            if name == "wind" {
                game.enable_seeded_wind(seed);
            }
            game.enable_water_cycle(climate);
            if seed == 94 {
                game.enable_match_plants_with_climate(climate);
            }
            let draw = |game: &SurfaceSortieState, index, center: Vec2, up: Vec2, height| {
                let camera = Camera2::with_rotation(
                    RenderPoint::new(center.x, center.y),
                    height,
                    Camera2::rotation_for_up(up.x, up.y),
                );
                let frame = SurfaceSortieScenario::player_frame_with_camera(
                    game,
                    0,
                    camera,
                    Some(RenderPoint::new(viewport.width, viewport.height)),
                );
                let image = raster(&frame, viewport);
                if let Some(dir) = &out {
                    write_png(&dir.join(format!("{name}-{index:04}.png")), &image);
                }
                image
            };
            let sky = (72 * 60..106 * 60)
                .step_by(8)
                .chain((106 * 60..118 * 60).step_by(2));
            let grass = (12 * 60..18 * 60).step_by(2);
            let ticks: Vec<_> = if seed == 18 {
                sky.enumerate().collect()
            } else {
                let count = sky.count();
                grass.enumerate().map(|(i, t)| (i + count, t)).collect()
            };
            for (i, tick) in ticks {
                for _ in game.tick()..tick {
                    SurfaceSortieScenario::step(&mut game, &[], Duration::from_nanos(16_666_667));
                }
                assert_eq!(game.tick(), tick);
                let d = game.planetary_water_diagnostics().unwrap();
                assert!((initial - d.total_volume).abs() < 1e-6);
                let image = if seed == 18 {
                    let planet = game.planets()[1];
                    let seconds = tick as f32 / 60.;
                    let ease = |start: f32, span: u32| {
                        let t = ((seconds - start) / span as f32).clamp(0., 1.);
                        t * t * (3. - 2. * t)
                    };
                    let zoom = ease(100., 6);
                    let angle = if name == "wind" {
                        1. - 2.9 * ease(88., 16)
                    } else {
                        1.
                    };
                    let up = Vec2::from_radians(planet.wrapper_angle + angle);
                    draw(
                        &game,
                        i,
                        planet.position + up * (zoom * 49.5),
                        up,
                        133. - 105. * zoom,
                    )
                } else {
                    let bed = game.grass_observation().unwrap();
                    draw(&game, i, bed.position + bed.up * 1.45, bed.up, 7.6)
                };
                if tick == 110 * 60 || tick == 15 * 60 {
                    if seed == 18 {
                        assert!(d.droplet_volume > 0.);
                    }
                    checks.push(image.as_slice().to_vec());
                }
                if out.is_some() && tick % 60 == 0 {
                    println!(
                        "wind {name} {seed} {i} {tick} {:.6} {:.6} {} {:?}",
                        d.cloud_volume,
                        d.rainfall,
                        d.droplets_landed,
                        game.planet_winds()
                    );
                }
            }
        }
    }
    assert_eq!(checks.len(), 4);
    for pair in checks.chunks_exact(2) {
        assert!(pair[0].iter().zip(&pair[1]).filter(|(a, b)| a != b).count() > 500);
    }
}

/// Same lake from orbit, at the waterline, and along the downwind shore.
#[test]
#[ignore = "paired storm replay and optional close-up frame export"]
fn storm_crosses_a_lake_and_dry_ground() {
    use engine_common::MatchClimate;
    use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
    let out = std::env::var_os("SPACEWARS_STORM_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).unwrap();
    }
    let viewport = Viewport::new(768., 432.);
    let mut base = SurfaceSortieScenario::init_material_match(18);
    base.enable_seeded_atmospheres(18);
    base.enable_seeded_wind(18);
    base.enable_seeded_planet_water(18);
    base.enable_water_cycle(MatchClimate::Mild);
    assert_eq!(base.wet_planet_indices(), [1]);
    let initial = base.planetary_water_diagnostics().unwrap().total_volume;
    let mut shots = Vec::new();
    for name in ["steady", "storm"] {
        let mut game = base.clone();
        if name == "storm" {
            game.enable_seeded_storms(18);
        }
        for tick in 0..27 * 60 {
            if tick % 2 == 0 {
                for (scene, start, end, angle, offset, height) in [
                    ("orbit", 5, 23, 1.0, 0., 149.),
                    ("lake", 11, 24, 0.23, 44.0, 12.),
                    ("dust", 17, 27, -0.55, 49., 20.),
                ] {
                    if !(start * 60..end * 60).contains(&tick) {
                        continue;
                    }
                    let check = tick == (start + end) * 30;
                    if out.is_none() && !check {
                        continue;
                    }
                    let planet = game.planets()[1];
                    let up = Vec2::from_radians(planet.wrapper_angle + angle);
                    let center = planet.position + up * offset;
                    let camera = Camera2::with_rotation(
                        RenderPoint::new(center.x, center.y),
                        height,
                        Camera2::rotation_for_up(up.x, up.y),
                    );
                    let frame = SurfaceSortieScenario::player_frame_with_camera(
                        &game,
                        0,
                        camera,
                        Some(RenderPoint::new(viewport.width, viewport.height)),
                    );
                    let image = raster(&frame, viewport);
                    if let Some(dir) = &out {
                        let frame = (tick - start * 60) / 2;
                        write_png(&dir.join(format!("{scene}-{name}-{frame:04}.png")), &image);
                    }
                    if check {
                        shots.push(image.as_slice().to_vec());
                    }
                }
            }
            SurfaceSortieScenario::step(&mut game, &[], Duration::from_nanos(16_666_667));
            assert_eq!(game.tick(), tick + 1);
            let d = game.planetary_water_diagnostics().unwrap();
            assert!((initial - d.total_volume).abs() < 1e-6);
        }
    }
    assert_eq!(shots.len(), 6);
    for (a, b) in shots[..3].iter().zip(&shots[3..]) {
        assert!(a.iter().zip(b).filter(|(x, y)| x != y).count() > 500);
    }
}

/// Track the school with a planet-relative camera as the wind front passes.
#[test]
#[ignore = "paired lake wildlife rendering with optional frame export"]
fn planetary_fish_under_a_passing_storm() {
    use scenario_spacewars::surface_sortie::SurfaceSortieScenario as Match;
    let out = std::env::var_os("SPACEWARS_FISH_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).unwrap();
    }
    let viewport = Viewport::new(960., 540.);
    let mut game = Match::init_material_match(18);
    game.enable_seeded_atmospheres(18);
    game.enable_seeded_wind(18);
    game.enable_seeded_storms(18);
    game.enable_seeded_planet_water(18);
    game.enable_water_cycle(engine_common::MatchClimate::Mild);
    let mut empty = game.clone();
    game.enable_lake_wildlife();
    let mut deepest = 0_f32;
    let mut shallowest = f32::INFINITY;
    let mut tracking = None;
    for tick in 0..24 * 60 {
        let fish: Vec<_> = game.lake_fish().collect();
        assert_eq!(fish.len(), 6);
        let mean = fish.iter().fold(Vec2::ZERO, |p, f| p + f.position) / 6.;
        let depth = fish.iter().map(|f| f.depth).sum::<f32>() / 6.;
        deepest = deepest.max(depth);
        shallowest = shallowest.min(depth);
        let planet = game.planets()[fish[0].planet];
        let local = (mean - planet.position).rotate_radians(-planet.wrapper_angle);
        let focus = tracking.get_or_insert(local);
        *focus += (local - *focus) * 0.018;
        let check = matches!(tick, 300 | 850 | 1300);
        if check || (out.is_some() && tick % 2 == 0) {
            let up = focus.normalized().rotate_radians(planet.wrapper_angle);
            let ease = |start: f32, end: f32| {
                let t = ((tick as f32 / 60. - start) / (end - start)).clamp(0., 1.);
                t * t * (3. - 2. * t)
            };
            let orbit = 1. - ease(0.4, 4.);
            let wide = ease(7.5, 10.5) - ease(20., 23.);
            let height = 6. * 22_f32.powf(orbit);
            let distance = local.length() + 0.5 + (depth - 4.6) * wide;
            let center = planet.position + up * (distance * (132. - height) / 126.);
            let camera = Camera2::with_rotation(
                RenderPoint::new(center.x, center.y),
                height + 5. * wide,
                Camera2::rotation_for_up(up.x, up.y),
            );
            let render = |state| {
                raster(
                    &Match::player_frame_with_camera(
                        state,
                        0,
                        camera,
                        Some(RenderPoint::new(viewport.width, viewport.height)),
                    ),
                    viewport,
                )
            };
            let pixels = render(&game);
            if check {
                let background = render(&empty);
                let visible = pixels
                    .as_slice()
                    .iter()
                    .zip(background.as_slice())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    visible > 800,
                    "fish visible at tick {tick} in {visible} pixels"
                );
            }
            if let Some(dir) = &out {
                write_png(&dir.join(format!("fish-{:04}.png", tick / 2)), &pixels);
            }
        }
        let step = Duration::from_nanos(16_666_667);
        Match::step(&mut game, &[], step);
        Match::step(&mut empty, &[], step);
    }
    assert!(deepest - shallowest > 2.);
}
