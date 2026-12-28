use super::*;
use crate::thruster_visual_tests::{raster, svg, write_png};
use engine_common::{ClockEventKind, ClockEventProfile, ClockTimeFormat};

#[test]
fn centered_clock_and_wooden_floor_render_across_formats_and_layouts() {
    let output = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (name, viewport) in [
        ("picade", Viewport::new(1024.0, 768.0)),
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ] {
        for (format_name, time_format, hour) in [
            ("24h", ClockTimeFormat::TwentyFourHour, 23),
            ("12h", ClockTimeFormat::TwelveHour, 20),
        ] {
            let mut state = ClockScenario::init(
                ClockConfig {
                    // Steady lamps, which never change a frame on their own.
                    lamps: engine_common::ClockLampMode::Steady,
                    aspect_ratio: viewport.aspect_ratio(),
                    event_profile: ClockEventProfile::Off,
                    time_format,
                    ..Default::default()
                },
                42,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(hour, 58, 0).unwrap(),
                )],
                Duration::ZERO,
            );
            let mut scenario = ClockClientScenario {
                state,
                time: super::TimeSource::Host,
                last_emitted: Cell::new(None),
                benchmark: None,
                stations: Default::default(),
                duck_brain: None,
                crow_brain: None,
                tank_brain: None,
                leases: crate::director::LeaseTable::default(),
                scripted_duck_lease_claimed: false,
                scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
                scripted_tank_lease_claimed: [false; 2],
            };
            let normal = ClockScenario::render_frame(&scenario.state);
            let normal_pixels = raster(&normal, viewport);
            let width = normal_pixels.width() as usize;
            let height = normal_pixels.height() as usize;
            let at = |x, y| normal_pixels.as_slice()[y * width + x];
            // Both bands occupy 8%, with a shaded header and wooden floor.
            // Their warmer material stays distinct from the open interior.
            let header = at(width / 2, height * 4 / 100);
            let base = at(width / 2, height * 96 / 100);
            for wood in [header, base] {
                assert!(wood.r > wood.g && wood.g > wood.b);
            }
            let background = at(width / 2, height * 9 / 100);
            assert_eq!(background, at(width / 2, height * 91 / 100));
            assert_ne!(header, background);
            assert_ne!(base, background);
            // Bright cyan excludes dim guides, the frame, the AM/PM label
            // and the lamps' bulbs: amber glass, and a warm-white core
            // above rest.
            let lit: Vec<_> = normal_pixels
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(_, p)| p.r >= 60 && p.r < p.g && p.g >= 200 && p.b >= 200)
                .map(|(i, _)| (i % width, i / width))
                .collect();
            let top = lit.iter().map(|p| p.1).min().unwrap();
            let bottom = lit.iter().map(|p| p.1).max().unwrap();
            assert!(
                (top + bottom).abs_diff(height - 1) <= 1,
                "{name} {format_name}"
            );
            if time_format == ClockTimeFormat::TwentyFourHour {
                let left = lit.iter().map(|p| p.0).min().unwrap();
                let right = lit.iter().map(|p| p.0).max().unwrap();
                assert!((left + right).abs_diff(width - 1) <= 1);
            }
            assert_eq!(
                (scenario.state.body_count(), scenario.state.collider_count()),
                (0, 0)
            );

            for (label, event) in [
                ("idle", None),
                ("rain", Some(ClockEventKind::Rain)),
                ("falling", Some(ClockEventKind::Falling)),
                ("meltdown", Some(ClockEventKind::Meltdown)),
                ("marquee", Some(ClockEventKind::Marquee)),
            ] {
                if let Some(event) = event {
                    // At the fixture's reading rather than the wall clock's,
                    // which the client's preview would bring in, since the
                    // lamps in the band light by the time of day.
                    ClockScenario::step(
                        &mut scenario.state,
                        &[ClockAction::preview_event(event)],
                        Duration::ZERO,
                    );
                    if event == ClockEventKind::Falling {
                        let opened =
                            raster(&ClockScenario::render_frame(&scenario.state), viewport);
                        let bottom = (height - 3) * width;
                        assert_eq!(
                            opened.as_slice()[bottom + width / 2],
                            background,
                            "{name}: drain must cut through the wooden base"
                        );
                        assert_eq!(
                            opened.as_slice()[bottom + width / 4],
                            normal_pixels.as_slice()[bottom + width / 4],
                            "{name}: wood remains beneath the solid banks"
                        );
                    }
                    for _ in 0..120 {
                        scenario.step(&[], Duration::from_nanos(16_666_667));
                    }
                }
                let frames = scenario.render_frames(viewport);
                assert_eq!(frames, scenario.render_frames(viewport));
                let pixels = raster(&frames[0], viewport);
                let vector = svg(&frames[0], viewport);
                assert!(!vector.contains("NaN") && !vector.contains("inf"));
                // Events must not fade the canopy with the face or draw rain
                // into the band. Only the topmost full interior rows are used
                // to avoid edge antialiasing at fractional device pixels.
                for y in 0..height * 7 / 100 {
                    assert_eq!(
                        &pixels.as_slice()[y * width..(y + 1) * width],
                        &normal_pixels.as_slice()[y * width..(y + 1) * width],
                        "{name} {format_name} {label} row={y}"
                    );
                }
                if let Some(output) = &output {
                    let stem = format!("layout-{name}-{format_name}-{label}");
                    write_png(&output.join(format!("{stem}.png")), &pixels);
                    std::fs::write(output.join(format!("{stem}.svg")), vector).unwrap();
                }
            }
        }
    }
}
