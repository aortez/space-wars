//! Headless captures of the water edge test bed through both production adapters.
mod comparison;
mod splash;
use crate::{
    render::{self, Viewport},
    thruster_visual_tests::{raster, svg, write_png},
};
use engine_common::{
    Camera2, ClockEventKind, ClockEventProfile, ClockRainAmount, RenderPoint, Scenario,
};
use scenario_clock::water_fixture::{
    DigitRainFixture, DrainFixture, ImpactFixture, OpposedFixture, Profile, ResponsiveFloorFixture,
    WaterFixture,
};
use scenario_clock::{ClockAction, ClockConfig, ClockReading, ClockScenario};
use slint::{Rgb8Pixel, SharedPixelBuffer};
use std::time::Duration;

/// `length` of the cabinet's room units, which the water test beds' scenes
/// are laid out in, in meters.
fn units(length: f32) -> f32 {
    length * scenario_clock::water_fixture::scene_unit() as f32
}

// Four pixels per room unit, showing both lips and the outgoing jet. These
// checks always run in normal CI; no window, artifact export, or golden PNGs.
fn opposed_pixels(depths: [f64; 2], mixing: bool) -> SharedPixelBuffer<Rgb8Pixel> {
    let mut fixture = OpposedFixture::new(depths, mixing, false);
    for _ in 0..90 {
        fixture.step(1.0 / 60.0, [true; 2]);
    }
    let mut frame = fixture.frame();
    frame.camera = Camera2::new(RenderPoint::new(0.0, units(-35.0)), units(100.0));
    raster(&frame, Viewport::new(480.0, 400.0))
}

fn is_water(pixel: Rgb8Pixel) -> bool {
    // Includes the blue fill and cyan highlight, not the gray supports or sky.
    pixel.b > 180 && pixel.g > 100 && pixel.b.saturating_sub(pixel.r) > 80
}

#[test]
fn drain_wall_lab_keeps_rendered_water_outside_the_panels() {
    let output = std::env::var_os("SPACEWARS_WATER_EDGE_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let viewport = Viewport::new(800.0, 600.0);
    for mirrored in [false, true] {
        let mut fixture = DrainFixture::new(0.25, 5.0, mirrored);
        for tick in 1..=120 {
            fixture.step(1.0 / 60.0);
            if ![12, 30, 60, 120].contains(&tick) {
                continue;
            }
            let frame = fixture.frame();
            let vector =
                render::scene_primitives_from_frames(std::slice::from_ref(&frame), viewport);
            assert!(vector.len() < 1500);
            assert!(
                vector
                    .iter()
                    .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf"))
            );
            let pixels = raster(&frame, viewport);
            if let Some(output) = &output {
                let name = format!("drain-mirror-{mirrored}-tick-{tick}");
                write_png(&output.join(format!("{name}.png")), &pixels);
                std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport)).unwrap();
            }
            // Camera is 120 room units tall, centered at (0,-25). The
            // rasterizer fills inclusive floor/ceil x spans, reaching up to 1.5
            // pixels beyond an edge. Exact polygon clipping is checked
            // separately.
            let inside = pixels
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(i, pixel)| {
                    is_water(**pixel)
                        && fixture.inside_panel(
                            engine_core::Vec2::new(
                                units((*i % 800) as f32 / 5.0 + 0.1 - 80.0),
                                units(35.0 - (*i / 800) as f32 / 5.0 - 0.1),
                            ),
                            units(0.31),
                        )
                })
                .count();
            assert_eq!(
                inside, 0,
                "water inside panel: mirror={mirrored} tick={tick}"
            );
        }
    }
}

#[test]
fn responsive_floor_lab_captures_load_opening_and_passive_hull_exit() {
    let output = std::env::var_os("SPACEWARS_WATER_EDGE_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let mut fixture = ResponsiveFloorFixture::new(7.0, true);
    let viewport = Viewport::new(1200.0, 660.0);
    let mut peak = 0.0_f64;
    // The floor recloses within 5200 ticks at the world's pull; 2400 were
    // enough at the room's old one.
    for tick in 0..=5200 {
        if tick > 0 {
            fixture.step(if tick < 600 { 1.0 } else { 0.0 });
        }
        peak = peak.max(fixture.opening);
        if ![0, 60, 120, 240, 260, 480, 600, 900, 1500, 5200].contains(&tick) {
            continue;
        }
        let mut frame = fixture.frame();
        frame.camera = Camera2::new(RenderPoint::new(0.0, units(-10.0)), units(110.0));
        let vector = render::scene_primitives_from_frames(std::slice::from_ref(&frame), viewport);
        assert!(vector.len() < 1500);
        assert!(
            vector
                .iter()
                .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf"))
        );
        let pixels = raster(&frame, viewport);
        if tick <= 240 {
            assert!(pixels.as_slice().iter().filter(|p| is_water(**p)).count() > 100);
        }
        if tick == 260 {
            // Central merged jet, room units y=-15..-50. A previously detached
            // collision slice left several completely dry pixel rows here.
            // 2 s in at the room's old pull, 2.17 times as far at the world's.
            for row in 360..=570 {
                assert!(
                    (594..=606).any(|x| is_water(pixels.as_slice()[row * 1200 + x])),
                    "moving-floor jet broken at row {row}"
                );
            }
        }
        if let Some(output) = &output {
            let name = format!("responsive-floor-tick-{tick}");
            write_png(&output.join(format!("{name}.png")), &pixels);
            std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport)).unwrap();
        }
    }
    assert!(peak > 0.2);
    assert!(fixture.opening < 0.005);
    assert!(fixture.duck_exited);
    assert_eq!(fixture.deferrals, 0);
}

#[test]
fn water_impact_response_changes_visible_surface_without_extra_water_or_draw_items() {
    let output = std::env::var_os("SPACEWARS_WATER_EDGE_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let viewport = Viewport::new(1000.0, 400.0);
    let mut control = ImpactFixture::new(0.0);
    let mut response = ImpactFixture::new(0.25);
    assert_eq!(control.frame(), response.frame(), "identical before impact");
    let mut max_difference = 0;
    for tick in 1..=120 {
        control.step();
        response.step();
        let a = control.water.stats();
        let b = response.water.stats();
        assert!((a.pooled - b.pooled).abs() < 1e-8);
        assert_eq!(a.injected, b.injected);
        assert_eq!(a.parcels, b.parcels, "no cosmetic/splash parcels added");
        if ![6, 9, 12, 18, 30, 60, 120].contains(&tick) {
            continue;
        }
        let baseline = raster(&control.frame(), viewport);
        let actual = raster(&response.frame(), viewport);
        max_difference = max_difference.max(
            baseline
                .as_slice()
                .iter()
                .zip(actual.as_slice())
                .filter(|(a, b)| a != b)
                .count(),
        );
        let water_pixels = |image: &SharedPixelBuffer<Rgb8Pixel>| {
            image.as_slice().iter().filter(|p| is_water(**p)).count()
        };
        assert!(
            water_pixels(&baseline).abs_diff(water_pixels(&actual)) < 250,
            "surface motion must not visually manufacture water"
        );
        for (fixture, name) in [(&control, "control"), (&response, "response")] {
            let frame = fixture.frame();
            let vector =
                render::scene_primitives_from_frames(std::slice::from_ref(&frame), viewport);
            let items = frame
                .layers
                .iter()
                .map(|l| l.primitives.len())
                .sum::<usize>();
            assert_eq!(
                items,
                75 + fixture.water.stats().parcels * 2,
                "25 support + 50 water primitives + incoming compact drop (body + rim highlight); no overlays"
            );
            // The adapter may batch adjacent flat rectangles, unlike waves.
            assert!(!vector.is_empty() && vector.len() <= items);
            assert!(
                vector
                    .iter()
                    .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf"))
            );
            if let Some(output) = &output {
                let name = format!("water-impact-{name}-tick-{tick}");
                write_png(
                    &output.join(format!("{name}.png")),
                    &raster(&frame, viewport),
                );
                std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport)).unwrap();
            }
        }
    }
    assert_eq!(control.water.stats().impact_transfers, 0);
    assert_eq!(response.water.stats().impact_transfers, 1);
    assert!(
        max_difference >= 40,
        "response must survive actual rasterization: {max_difference}"
    );
}

/// Scan room units y=-40..-60, below the junction but above the receiving pool.
/// Every row must contain one connected jet, also connected to the next row.
/// Allow one pixel of discretization, not large holes or two crossing streams.
fn outgoing_jet(
    pixels: &SharedPixelBuffer<Rgb8Pixel>,
    max_width: usize,
) -> Result<Vec<f32>, String> {
    let mut centers = Vec::new();
    let mut previous: Option<(usize, usize)> = None;
    for row in 220..=300 {
        let wet: Vec<_> = (120..360)
            .filter(|x| is_water(pixels.as_slice()[row * 480 + x]))
            .collect();
        let (Some(&first), Some(&last)) = (wet.first(), wet.last()) else {
            return Err(format!("jet missing at row {row}"));
        };
        let width = last - first + 1;
        if width > max_width || width - wet.len() > 1 {
            return Err(format!(
                "split or over-wide jet at row {row}: span={width} wet={}",
                wet.len()
            ));
        }
        if let Some((old_first, old_last)) = previous
            && (first > old_last + 1 || old_first > last + 1)
        {
            return Err(format!(
                "jet disconnected between rows {} and {row}",
                row - 1
            ));
        }
        previous = Some((first, last));
        centers.push(wet.iter().sum::<usize>() as f32 / wet.len() as f32);
    }
    Ok(centers)
}

fn assert_both_sources_visible(pixels: &SharedPixelBuffer<Rgb8Pixel>) {
    // Room units x=+-22, y=2: inside both source pools, just behind the spill
    // lips.
    for x in [152, 328] {
        assert!(
            is_water(pixels.as_slice()[52 * 480 + x]),
            "source absent at x={x}"
        );
    }
}

#[test]
fn water_equal_streams_render_a_connected_downward_jet() {
    let mixed = opposed_pixels([5.0, 5.0], true);
    assert_both_sources_visible(&mixed);
    let centers = outgoing_jet(&mixed, 16).expect("equal streams must form one connected jet");
    assert!(
        centers.iter().all(|x| (*x - 240.0).abs() <= 6.0),
        "equal jet must stay centered: {centers:?}"
    );

    // Negative control: the former crossing streams must not satisfy the same
    // image contract, even though their volume and replay checks still pass.
    let unmixed = opposed_pixels([5.0, 5.0], false);
    assert_both_sources_visible(&unmixed);
    assert!(
        outgoing_jet(&unmixed, 16).is_err(),
        "pass-through control unexpectedly looks merged"
    );
}

#[test]
fn water_unequal_streams_render_a_connected_deflected_jet() {
    let mixed = opposed_pixels([15.0, 5.0], true);
    assert_both_sources_visible(&mixed);
    let centers = outgoing_jet(&mixed, 48).expect("unequal streams must form one connected jet");
    assert!(
        centers.iter().all(|x| *x > 256.0 && *x < 352.0),
        "stronger left stream must push the jet right: {centers:?}"
    );
    assert!(
        centers.last().unwrap() - centers.first().unwrap() >= 8.0,
        "jet must continue deflecting as it falls: {centers:?}"
    );

    let unmixed = opposed_pixels([15.0, 5.0], false);
    assert_both_sources_visible(&unmixed);
    assert!(
        outgoing_jet(&unmixed, 48).is_err(),
        "pass-through control unexpectedly looks merged"
    );
}

#[test]
fn digit_rain_lab_captures_production_renderers() {
    let output = std::env::var_os("SPACEWARS_WATER_EDGE_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let mut fixture = DigitRainFixture::new(8, 7);
    let viewport = Viewport::new(600.0, 840.0);
    // Between horizontal rows, excluding the vertical digit bars and their
    // outlines. Include both sides of the right bar for the later digit "1".
    // The clock's cyan pixels must not be mistaken for water.
    let cascade_pixels = |pixels: &SharedPixelBuffer<Rgb8Pixel>| {
        (455..510)
            .flat_map(|y| (220..398).chain(443..460).map(move |x| y * 600 + x))
            .filter(|i| is_water(pixels.as_slice()[*i]))
            .count()
    };
    assert_eq!(cascade_pixels(&raster(&fixture.frame(), viewport)), 0);
    assert_eq!(
        cascade_pixels(&raster(&DigitRainFixture::new(1, 7).frame(), viewport)),
        0
    );
    // At the world's pull the drips come down in pulses: look for water
    // between the bars in the half second up to each moment, not in one frame.
    let mut last_wet = 0;
    for tick in 1..=600 {
        if tick >= 360 && fixture.digit() != 1 {
            // A valid digit can only be deferred by release-capacity pressure.
            let _ = fixture.set_digit(1);
        }
        fixture.step(tick < 480);
        if tick < 480 && cascade_pixels(&raster(&fixture.frame(), viewport)) > 0 {
            last_wet = tick;
        }
        if ![120, 240, 359, 361, 420, 600].contains(&tick) {
            continue;
        }
        let frame = fixture.frame();
        let pixels = raster(&frame, viewport);
        let vector = render::scene_primitives_from_frames(std::slice::from_ref(&frame), viewport);
        assert!(
            vector
                .iter()
                .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf"))
        );
        assert!(vector.len() <= 2400);
        // Water in the otherwise empty vertical interval between the middle
        // and bottom bars. This runs in CI, not only during artifact export.
        if tick < 480 {
            assert!(
                tick - last_wet <= 30,
                "no visible cascading water in the half second to tick {tick}"
            );
        } else {
            // Two seconds after rain stops there needn't be a drop between
            // these bars. Unlike the unbatched control, thin residual films
            // no longer keep drawing nearly volume-free streams forever.
            assert!(fixture.water.stats().drained > 0.0);
        }
        if let Some(output) = &output {
            let name = format!("digit-rain-tick-{tick}");
            write_png(&output.join(format!("{name}.png")), &pixels);
            std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport)).unwrap();
        }
    }
    assert_eq!(fixture.digit(), 1);
}

#[test]
fn digit_runoff_is_visible_without_rain_crossing_the_pixel_probe() {
    let viewport = Viewport::new(600.0, 840.0);
    let mut fixture = DigitRainFixture::new(8, 0);
    // Below the top-left block, clear of its outline and the vertical bars.
    // No source rain: blue here MUST have left the wetted block.
    let runoff_pixels = |pixels: &SharedPixelBuffer<Rgb8Pixel>| {
        (195..220)
            .flat_map(|y| (210..280).map(move |x| y * 600 + x))
            .filter(|i| is_water(pixels.as_slice()[*i]))
            .count()
    };
    assert_eq!(runoff_pixels(&raster(&fixture.frame(), viewport)), 0);
    // Pool 2 is the first top-row cell, x=-18 in the real seven-segment layout.
    let unit = scenario_clock::water_fixture::scene_unit();
    fixture
        .water
        .add_to_pool(2, -18.0 * unit, 6.0 * unit * unit)
        .unwrap();
    let mut visible = 0;
    for tick in 1..=120 {
        fixture.step(false);
        if tick % 6 == 0 {
            visible = visible.max(runoff_pixels(&raster(&fixture.frame(), viewport)));
        }
    }
    assert!(fixture.water.stats().drip_parcels_emitted > 0);
    assert!(visible >= 4, "runoff must survive rasterization: {visible}");
}

#[test]
fn four_digit_rain_lab_captures_share_the_bounded_renderer_path() {
    let output = std::env::var_os("SPACEWARS_WATER_EDGE_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let viewport = Viewport::new(1200.0, 630.0);
    let mut fixture = DigitRainFixture::row([8; 4], 7, true);
    let below_lane = |pixels: &SharedPixelBuffer<Rgb8Pixel>, lane: usize| {
        let left = 120 + 252 * lane;
        (445..490)
            .flat_map(|y| (left..left + 190).map(move |x| y * 1200 + x))
            .filter(|i| is_water(pixels.as_slice()[*i]))
            .count()
    };
    let dry = raster(&fixture.frame(), viewport);
    for lane in 0..4 {
        assert_eq!(
            below_lane(&dry, lane),
            0,
            "probe must exclude the digit and floor"
        );
    }
    // Compact droplets fall in pulses; track the last wet frame per lane
    // over a half-second window, matching digit_rain_lab_captures_production_renderers.
    let mut last_wet = [0u64; 4];
    for tick in 1..=420 {
        if tick == 360 {
            fixture.set_digits(&[1; 4]).unwrap();
        }
        fixture.step(true);
        let probe_frame = (210..=240).contains(&tick) || [361, 420].contains(&tick);
        if !probe_frame {
            continue;
        }
        let frame = fixture.frame();
        let pixels = raster(&frame, viewport);
        for (lane, last) in last_wet.iter_mut().enumerate() {
            if below_lane(&pixels, lane) > 0 {
                *last = tick;
            }
        }
        if ![240, 361, 420].contains(&tick) {
            continue;
        }
        let vector = render::scene_primitives_from_frames(std::slice::from_ref(&frame), viewport);
        assert!(
            vector
                .iter()
                .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf"))
        );
        assert!(vector.len() <= 3600);
        // Rain reaches all four lanes. Retirement is intentionally intermittent;
        // a released drop need not already be below every digit one tick later.
        let mut total = 0;
        for (lane, &last) in last_wet.iter().enumerate() {
            let wet = below_lane(&pixels, lane);
            if tick == 240 {
                assert!(
                    tick - last <= 30,
                    "no visible cascading water below lane {lane} in the half second to tick {tick}"
                );
            }
            total += wet;
        }
        assert!(total > 0, "all cascading water disappeared at tick {tick}");
        if let Some(output) = &output {
            let name = format!("four-digit-rain-tick-{tick}");
            write_png(&output.join(format!("{name}.png")), &pixels);
            std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport)).unwrap();
        }
    }
}

#[test]
fn live_clock_rain_captures_wet_digits_and_a_time_correction_on_both_layouts() {
    let output = std::env::var_os("SPACEWARS_WATER_EDGE_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (w, h) in [(1024, 768), (800, 480), (480, 800)] {
        let config = ClockConfig {
            aspect_ratio: w as f32 / h as f32,
            time_format: engine_common::ClockTimeFormat::TwentyFourHour,
            event_profile: ClockEventProfile::Off,
            rain_amount: ClockRainAmount::Heavy,
            ..ClockConfig::default()
        };
        let mut state = ClockScenario::init(config, 7);
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(8, 8, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::Rain),
            ],
            Duration::ZERO,
        );
        let viewport = Viewport::new(w as f32, h as f32);
        let mut dry = ClockScenario::init(config, 7);
        let end = state.event_duration_ticks(ClockEventKind::Rain);
        // The 20 s of rain keep their moments. The drain's are as far in as on
        // the cabinet at the display's pace: a third of the way, 868 ticks in
        // there, and its last tick, where it ends at 3804.
        let third = 1200 + state.room_ticks(868);
        let drained = 1200 + state.room_ticks(2604);
        for tick in 1..=end {
            let reading = ClockReading::new(
                if tick < 600 { 8 } else { 11 },
                if tick < 600 { 8 } else { 11 },
                0,
            )
            .unwrap();
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(reading)],
                Duration::from_nanos(16_666_667),
            );
            if tick == end {
                assert!(state.rain_state().is_none());
                assert_eq!(state.floor_mode(), engine_common::ClockFloorMode::Closed);
                assert_eq!((state.body_count(), state.collider_count()), (0, 0));
                assert_eq!(
                    ClockScenario::render_frame(&state),
                    ClockScenario::render_frame(&dry)
                );
                continue;
            }
            if ![300, 599, 601, 660, 1200, third, drained - 1, end - 1].contains(&tick) {
                continue;
            }
            let rain = state.rain_state().unwrap();
            assert_eq!(
                state.floor_mode(),
                engine_common::ClockFloorMode::EventOwned
            );
            assert!(rain.floor_open_milli <= 1000);
            assert_eq!(rain.floor_motion_deferrals, 0);
            assert_eq!(rain.surface_digits, state.display().digits);
            assert!(!rain.surface_change_pending);
            if tick < 600 {
                assert!(rain.surface_water_microunits > 0);
                assert!(rain.surface_impacts > 0);
            }
            let frame = ClockScenario::render_frame(&state);
            let pixels = raster(&frame, viewport);
            let vector =
                render::scene_primitives_from_frames(std::slice::from_ref(&frame), viewport);
            assert!(
                vector
                    .iter()
                    .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf"))
            );
            assert!(vector.len() <= 3600);
            ClockScenario::step(
                &mut dry,
                &[ClockAction::set_reading(reading)],
                Duration::ZERO,
            );
            let dry_pixels = raster(&ClockScenario::render_frame(&dry), viewport);
            // Exclude the unchanged cyan face by comparing a same-reading dry
            // control. No artifact flag is required for the pixel assertion.
            let wet = pixels
                .as_slice()
                .iter()
                .zip(dry_pixels.as_slice())
                .filter(|(p, dry)| is_water(**p) && !is_water(**dry))
                .count();
            if tick <= third {
                assert!(
                    wet > 20,
                    "missing live water: {w}x{h} tick={tick} wet={wet}"
                );
            }
            if let Some(output) = &output {
                let name = format!("clock-digit-rain-{w}x{h}-tick-{tick}");
                write_png(&output.join(format!("{name}.png")), &pixels);
                std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport)).unwrap();
            }
        }
    }
}

#[test]
fn water_edge_lab_captures_production_renderers() {
    let output = std::env::var_os("SPACEWARS_WATER_EDGE_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    let mut html = String::from(
        "<!doctype html><meta charset=utf-8><title>Water edge lab</title><style>body{background:#151926;color:#eee;font:16px system-ui}img{max-width:100%}a{color:#8de}</style><h1>Water edge lab</h1><p>Production raster PNGs and vector SVGs. Steps retain their cliffs; ramps use continuous beds and tangent outfalls.</p>",
    );
    for profile in [Profile::Ledge, Profile::Steps, Profile::Ramp] {
        for mirrored in [false, true] {
            for depth in [1.0, 5.0, 15.0] {
                let mut fixture = WaterFixture::new(depth, mirrored, profile);
                for tick in 1..=120 {
                    fixture.step(1.0 / 60.0, tick <= 60);
                    if ![30, 60, 120].contains(&tick) {
                        continue;
                    }
                    let frame = fixture.frame();
                    let viewport = Viewport::new(1200.0, 660.0);
                    let pixels = raster(&frame, viewport);
                    let vector = render::scene_primitives_from_frames(
                        std::slice::from_ref(&frame),
                        viewport,
                    );
                    assert!(
                        vector
                            .iter()
                            .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf"))
                    );
                    assert!(vector.len() <= 1200);
                    assert!(pixels.as_slice().iter().any(|p| p.b > 180 && p.g > 100));
                    if matches!(profile, Profile::Ledge) && tick <= 60 {
                        // A near-lip scan in actual output pixels. Leave one
                        // pixel for discretization; this is not an SVG oracle.
                        let surface = fixture.water.pools()[0].columns().next().unwrap().surface;
                        let surface = surface / scenario_clock::water_fixture::scene_unit();
                        let top = ((30.0 - surface) * 6.0).ceil() as usize;
                        let x = if mirrored { 898 } else { 301 };
                        let wet = (top..180)
                            .filter(|y| {
                                let p = pixels.as_slice()[y * 1200 + x];
                                p.b > 180 && p.g > 100
                            })
                            .count();
                        assert!(
                            wet as f64 / (180 - top) as f64 >= 0.8,
                            "raster lip lost thickness: {mirrored} {depth} {tick}"
                        );
                    }
                    let name = format!(
                        "{}-{}-depth-{depth}-tick-{tick}",
                        profile.name(),
                        if mirrored { "left" } else { "right" }
                    );
                    if let Some(output) = &output {
                        write_png(&output.join(format!("{name}.png")), &pixels);
                        std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport))
                            .unwrap();
                        html.push_str(&format!("<h2>{name}</h2><a href='{name}.svg'>Vector SVG</a><br><img src='{name}.png'>"));
                    }
                }
            }
        }
    }
    for (depths, name) in [
        ([5.0, 5.0], "equal-5"),
        ([15.0, 15.0], "equal-15"),
        ([15.0, 5.0], "unequal"),
    ] {
        for mixing in [false, true] {
            let mut fixture = OpposedFixture::new(depths, mixing, false);
            for tick in 1..=180 {
                fixture.step(1.0 / 60.0, [true, tick <= 90]);
                if ![30, 60, 90, 180].contains(&tick) {
                    continue;
                }
                let frame = fixture.frame();
                let viewport = Viewport::new(1200.0, 660.0);
                if let Some(output) = &output {
                    let name = format!("opposed-{name}-mix-{mixing}-tick-{tick}");
                    write_png(
                        &output.join(format!("{name}.png")),
                        &raster(&frame, viewport),
                    );
                    std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport))
                        .unwrap();
                    html.push_str(&format!("<h2>{name}</h2><a href='{name}.svg'>Vector SVG</a><br><img src='{name}.png'>"));
                }
            }
            assert_eq!(fixture.water.stats().spill_merges > 0, mixing);
        }
    }
    if let Some(output) = &output {
        // Include the actual event as well as isolated transport fixtures.
        // Artifact-only: the full event's logic is covered in scenario-clock.
        for (w, h) in [(1024.0, 768.0), (800.0, 480.0)] {
            let mut state = ClockScenario::init(
                ClockConfig {
                    event_profile: ClockEventProfile::Off,
                    rain_amount: ClockRainAmount::Heavy,
                    ..ClockConfig::default()
                },
                7,
            );
            state.set_aspect_ratio(w / h);
            ClockScenario::step(
                &mut state,
                &[
                    ClockAction::set_reading(ClockReading::new(12, 34, 56).unwrap()),
                    ClockAction::preview_event(ClockEventKind::Rain),
                ],
                Duration::ZERO,
            );
            for tick in 1..=1200 {
                ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
                if ![300, 600, 900, 1200].contains(&tick) {
                    continue;
                }
                let frame = ClockScenario::render_frame(&state);
                let viewport = Viewport::new(w, h);
                let name = format!("clock-heavy-rain-{w}x{h}-tick-{tick}");
                write_png(
                    &output.join(format!("{name}.png")),
                    &raster(&frame, viewport),
                );
                std::fs::write(output.join(format!("{name}.svg")), svg(&frame, viewport)).unwrap();
                html.push_str(&format!(
                    "<h2>{name}</h2><a href='{name}.svg'>Vector SVG</a><br><img src='{name}.png'>"
                ));
            }
        }
        std::fs::write(output.join("index.html"), html).unwrap();
    }
}
