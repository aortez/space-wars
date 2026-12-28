use super::capture::{render, save};
use super::*;
use engine_common::{ClockEventProfile, ClockLampMode, ClockThemeChoice, ClockTimeFormat};

const VIEWPORTS: [Viewport; 3] = [
    Viewport::new(800.0, 480.0),
    Viewport::new(1024.0, 768.0),
    Viewport::new(480.0, 800.0),
];

/// The idle face on Christmas Eve at 21:34, with its date, in `theme`, under
/// Steady lamps.
fn face(
    viewport: Viewport,
    theme: ClockThemeChoice,
    time_format: ClockTimeFormat,
) -> ClockClientScenario {
    let config = ClockConfig {
        lamps: ClockLampMode::Steady,
        aspect_ratio: viewport.aspect_ratio(),
        event_profile: ClockEventProfile::Off,
        show_date: true,
        theme,
        time_format,
        ..ClockConfig::default()
    };
    let mut state = ClockScenario::init(config, 7);
    let reading = ClockReading::new(21, 34, 0)
        .unwrap()
        .with_date(ClockDate::new(2026, 12, 24).unwrap());
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(reading)],
        Duration::ZERO,
    );
    ClockClientScenario {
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
    }
}

/// Pixels near `color`, each channel within `slack` of it, 0 to 255.
fn near(pixels: &slint::SharedPixelBuffer<slint::Rgb8Pixel>, color: [u8; 3], slack: u8) -> usize {
    pixels
        .as_slice()
        .iter()
        .filter(|p| {
            [p.r, p.g, p.b]
                .iter()
                .zip(color)
                .all(|(&have, want)| have.abs_diff(want) <= slack)
        })
        .count()
}

#[test]
fn christmas_dresses_the_face_and_lights_its_bulbs_in_the_rasters_pixels() {
    let day = ClockTimeFormat::TwentyFourHour;
    for viewport in VIEWPORTS {
        let size = format!("{}x{}", viewport.width, viewport.height);
        let (normal_frames, normal) =
            render(&face(viewport, ClockThemeChoice::Normal, day), viewport);
        let (christmas_frames, christmas) =
            render(&face(viewport, ClockThemeChoice::Christmas, day), viewport);
        save(&normal, &format!("theme-{size}-normal-raster.png"));
        save(&christmas, &format!("theme-{size}-christmas-raster.png"));
        assert_ne!(normal_frames, christmas_frames, "{size}");
        // The cyan digits turn warm white.
        let cyan = [84, 240, 232];
        let warm = [255, 232, 194];
        assert!(near(&normal, cyan, 24) > 500, "{size}");
        assert_eq!(near(&christmas, cyan, 24), 0, "{size}");
        assert!(near(&christmas, warm, 24) > 500, "{size}");
        assert_eq!(near(&normal, warm, 24), 0, "{size}");
        // A bulb of every color lights up, and Normal has none.
        for bulb in [[255, 51, 41], [255, 184, 56], [56, 224, 87], [71, 128, 255]] {
            assert!(near(&christmas, bulb, 24) > 100, "{size} {bulb:?}");
            assert_eq!(near(&normal, bulb, 24), 0, "{size} {bulb:?}");
        }
        // The PM mark turns holly red.
        let (_, twelve) = render(
            &face(
                viewport,
                ClockThemeChoice::Christmas,
                ClockTimeFormat::TwelveHour,
            ),
            viewport,
        );
        save(&twelve, &format!("theme-{size}-christmas-12h-raster.png"));
        let holly = [235, 107, 102];
        assert!(near(&twelve, holly, 16) > 20, "{size}");
        assert!(
            near(&christmas, holly, 16) < near(&twelve, holly, 16),
            "{size}"
        );
    }
}

#[test]
fn afterglow_styles_change_the_visible_reading_in_each_event() {
    use ClockEventKind::{Coins, Explosion, Falling, Life, Meltdown};
    use engine_common::{ClockAfterglow, ClockEventKind};

    for (event, viewport, ticks) in [
        (Falling, VIEWPORTS[0], 240),
        (Explosion, VIEWPORTS[0], 130),
        (Coins, VIEWPORTS[1], 220),
        (Meltdown, VIEWPORTS[2], 540),
        (Life, VIEWPORTS[0], 360),
    ] {
        let (theme, format) = if event == Meltdown {
            (ClockThemeChoice::Christmas, ClockTimeFormat::TwelveHour)
        } else {
            (ClockThemeChoice::Normal, ClockTimeFormat::TwentyFourHour)
        };
        let mut clock = face(viewport, theme, format);
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::preview_event(event)],
            Duration::ZERO,
        );
        for _ in 0..ticks {
            ClockScenario::step(&mut clock.state, &[], Duration::from_secs_f64(1.0 / 60.0));
        }
        // Compare the same instant without advancing the pieces or the lamps.
        let mut seen = Vec::new();
        let mut random = None;
        for style in ClockAfterglow::ALL {
            let mut settings = clock.state.settings();
            settings.afterglow = style;
            ClockScenario::step(
                &mut clock.state,
                &[ClockAction::configure(settings)],
                Duration::ZERO,
            );
            let (_, pixels) = render(&clock, viewport);
            save(
                &pixels,
                &format!("afterglow-{}-{style:?}.png", event.as_str()),
            );
            if style == ClockAfterglow::Random {
                random = Some(pixels);
                continue;
            }
            for (_, previous) in &seen {
                let changed = pixels
                    .as_slice()
                    .iter()
                    .zip(previous)
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    changed > 100,
                    "{event:?} {style:?} differs by only {changed} pixels"
                );
            }
            seen.push((style, pixels.as_slice().to_vec()));
        }
        let random = random.unwrap();
        assert!(
            seen.iter().any(|(style, pixels)| {
                *style != ClockAfterglow::Off && pixels == random.as_slice()
            }),
            "{event:?} must draw one of the four styles"
        );
    }
}

#[test]
fn christmas_lights_reach_each_crown_on_a_december_night() {
    use engine_common::ClockEventKind;

    for viewport in VIEWPORTS.into_iter().chain([Viewport::new(1280., 720.)]) {
        let size = format!("{}x{}", viewport.width, viewport.height);
        let mut clock = face(
            viewport,
            ClockThemeChoice::Auto,
            ClockTimeFormat::TwentyFourHour,
        );
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::trigger_event(ClockEventKind::Evergreen)],
            Duration::ZERO,
        );
        let mut tick = 0;
        for target in [600, 1679] {
            while tick < target {
                ClockScenario::step(&mut clock.state, &[], Duration::from_nanos(16_666_667));
                tick += 1;
            }
            let (frames, pixels) = render(&clock, viewport);
            assert_eq!(frames, clock.render_frames(viewport));
            save(&pixels, &format!("theme-{size}-grove-{tick}.png"));
            let scale = viewport.height / scenario_clock::room_height(viewport.aspect_ratio());
            let trees = clock.state.evergreens();
            assert!(trees.len() >= 2, "{size}");
            for tree in trees {
                let root = tree.plate.motion.position;
                let x = viewport.width * 0.5 + root.x * scale;
                let y = viewport.height * 0.5 - root.y * scale;
                // Look for the gold rims in the crown, clear of the string
                // at the top of the room and distinct from snow and digits.
                let gold = pixels
                    .as_slice()
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| {
                        let dx = (i % pixels.width() as usize) as f32 - x;
                        let dy = y - (i / pixels.width() as usize) as f32;
                        dx.abs() < 7. * scale
                            && (2. * scale..16. * scale).contains(&dy)
                            && p.r > 235
                            && (155..210).contains(&p.g)
                            && p.b < 100
                    })
                    .count();
                assert!(
                    gold >= 4,
                    "{size} tick {tick} at {root:?}: {gold} gold pixels"
                );
            }
        }
    }
}

/// Auto's nights go by the host's local time, as the reading takes it, so one
/// instant can be a December evening in one zone and the afternoon before in
/// the next. A zone that changes takes the theme of the reading it gives,
/// either way, with nothing made up in between.
#[test]
fn autos_nights_follow_the_hosts_local_time_in_every_zone() {
    use chrono::{FixedOffset, TimeZone, Utc};
    use engine_common::ClockTheme::{Christmas, Normal};
    let config = ClockConfig {
        theme: ClockThemeChoice::Auto,
        event_profile: ClockEventProfile::Off,
        ..ClockConfig::default()
    };
    let mut state = ClockScenario::init(config, 7);
    let mut wears = |utc: chrono::DateTime<Utc>, hours: i32| {
        let zone = FixedOffset::east_opt(hours * 3600).unwrap();
        let reading = clock_reading_from_local(utc.with_timezone(&zone));
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(reading)],
            Duration::ZERO,
        );
        state.theme()
    };
    let first = Utc.with_ymd_and_hms(2026, 12, 2, 2, 0, 0).unwrap();
    // 17:00 on December 1.
    assert_eq!(wears(first, -9), Normal);
    // 18:00 on December 1, the first evening.
    assert_eq!(wears(first, -8), Christmas);
    // 02:00 on December 2, still December 1's night.
    assert_eq!(wears(first, 0), Christmas);
    // 07:00 on December 2, the morning after.
    assert_eq!(wears(first, 5), Normal);
    // The zone set back to 17:00 on December 1.
    assert_eq!(wears(first, -9), Normal);
    let last = Utc.with_ymd_and_hms(2027, 1, 1, 14, 0, 0).unwrap();
    // 05:00 on January 1, still December 31's night.
    assert_eq!(wears(last, -9), Christmas);
    // 06:00 on January 1, when the last night ends.
    assert_eq!(wears(last, -8), Normal);
    // 04:00 on January 2, a January night.
    assert_eq!(wears(last, 14), Normal);
    // The zone set back to 05:00 on January 1.
    assert_eq!(wears(last, -9), Christmas);
}

#[test]
fn christmas_deep_snowpack_builds_organic_drifts_in_the_rasters_pixels() {
    use engine_common::{ClockEventKind, ClockSnowAmount};
    let dt = Duration::from_nanos(16_666_667);
    for viewport in [Viewport::new(800.0, 480.0), Viewport::new(1024.0, 768.0)] {
        let size = format!("{}x{}", viewport.width, viewport.height);
        let mut clock = face(
            viewport,
            ClockThemeChoice::Christmas,
            ClockTimeFormat::TwelveHour,
        );
        let mut settings = clock.state.settings();
        settings.snow_amount = ClockSnowAmount::Deep;
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );
        // Grow a lit evergreen grove first, then replace with a Deep Snowstorm.
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::trigger_event(ClockEventKind::Evergreen)],
            Duration::ZERO,
        );
        for _ in 0..380 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::preview_event(ClockEventKind::Snow)],
            Duration::ZERO,
        );
        let base_clock = face(
            viewport,
            ClockThemeChoice::Christmas,
            ClockTimeFormat::TwelveHour,
        );
        let (_, bare_pixels) = render(&base_clock, viewport);
        // Capture early mound buildup (~9s), duck rolling snowball (~30s),
        // finished pixel snowman with crow perched on top hat (~41s),
        // calm showcase (~45.5s), and mid pixel-row melt (~52s).
        let mut tick = 0usize;
        for (target, label) in [
            (540, "early"),
            (1800, "rolling"),
            (2480, "crow-perch"),
            (2720, "peak"),
            (3120, "melt"),
        ] {
            while tick < target {
                ClockScenario::step(&mut clock.state, &[], dt);
                tick += 1;
            }
            let (frames, pixels) = render(&clock, viewport);
            assert_eq!(frames, clock.render_frames(viewport));
            save(&pixels, &format!("xmas-{size}-deep-snow-{label}.png"));
            if label == "peak" {
                let snow = clock.state.snow_state().expect("deep snow active");
                assert!(snow.deep_drift, "{size}: {snow:?}");
                assert!(snow.peak_drift_milli > 18_000, "{size}: {snow:?}");
                // Verify substantial ice-blue snowpack pixels in the lower half
                // AND bright orange pixel carrot nose from the finished snowman.
                let w = pixels.width() as usize;
                let h = pixels.height() as usize;
                let snowbank_band = |img: &slint::SharedPixelBuffer<slint::Rgb8Pixel>| {
                    img.as_slice()
                        .iter()
                        .enumerate()
                        .filter(|&(i, p)| {
                            let row = i / w;
                            row > h * 55 / 100
                                && row < h * 92 / 100
                                && p.b > 170
                                && p.r > 130
                                && p.g > 155
                                && p.b >= p.r
                        })
                        .count()
                };
                let with_pack = snowbank_band(&pixels);
                let without_pack = snowbank_band(&bare_pixels);
                assert!(
                    with_pack > without_pack + 15_000,
                    "{size}: snowpack missing in lower band (with={with_pack}, bare={without_pack})"
                );
                let carrot_px = near(&pixels, [247, 112, 23], 30);
                let bare_carrot_px = near(&bare_pixels, [247, 112, 23], 30);
                assert!(
                    carrot_px > bare_carrot_px + 6,
                    "{size}: pixel snowman carrot missing (with={carrot_px}, bare={bare_carrot_px})"
                );
            }
        }
    }
}

#[test]
fn christmas_fireside_cocoa_renders_fire_mugs_and_birds_in_the_rasters_pixels() {
    use engine_common::ClockEventKind;
    let dt = Duration::from_nanos(16_666_667);
    for viewport in [Viewport::new(800.0, 480.0), Viewport::new(1024.0, 768.0)] {
        let size = format!("{}x{}", viewport.width, viewport.height);
        let mut clock = face(
            viewport,
            ClockThemeChoice::Christmas,
            ClockTimeFormat::TwelveHour,
        );
        // Grow a lit evergreen grove first so the hearth sets up beside it.
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::trigger_event(ClockEventKind::Evergreen)],
            Duration::ZERO,
        );
        for _ in 0..380 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        let (_, bare_pixels) = render(&clock, viewport);
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::preview_event(ClockEventKind::Cocoa)],
            Duration::ZERO,
        );
        // Step into the cozy fireside phase (mid-marshmallow toast & glowing flames).
        for _ in 0..1360 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        assert_eq!(clock.state.event_kind(), Some(ClockEventKind::Cocoa));
        let (frames, pixels) = render(&clock, viewport);
        assert_eq!(frames, clock.render_frames(viewport));
        save(&pixels, &format!("xmas-{size}-fireside-cocoa.png"));
        // Restrict to the floor-level fireside band (below digits, above wood rail)
        // so string lights and PM indicators cannot satisfy these assertions.
        let w = pixels.width() as usize;
        let h = pixels.height() as usize;
        let floor_band = |img: &slint::SharedPixelBuffer<slint::Rgb8Pixel>,
                          pred: fn(&slint::Rgb8Pixel) -> bool| {
            img.as_slice()
                .iter()
                .enumerate()
                .filter(|&(i, p)| {
                    let row = i / w;
                    row > h * 72 / 100 && row < h * 92 / 100 && pred(p)
                })
                .count()
        };
        let is_flame = |p: &slint::Rgb8Pixel| p.r > 225 && (90..175).contains(&p.g) && p.b < 65;
        let is_duck = |p: &slint::Rgb8Pixel| p.r > 235 && p.g > 210 && p.b < 60;
        let is_scarf_or_mug = |p: &slint::Rgb8Pixel| p.r > 180 && p.g < 75 && p.b < 75;
        assert!(
            floor_band(&pixels, is_flame) > floor_band(&bare_pixels, is_flame) + 25,
            "{size}: campfire flames missing in fireside band"
        );
        assert!(
            floor_band(&pixels, is_duck) > floor_band(&bare_pixels, is_duck) + 30,
            "{size}: yellow duck missing in fireside band"
        );
        assert!(
            floor_band(&pixels, is_scarf_or_mug) > floor_band(&bare_pixels, is_scarf_or_mug) + 20,
            "{size}: holly-red scarf/mug missing in fireside band"
        );
    }
}

#[test]
fn christmas_santa_duck_renders_hat_sack_and_presents_in_the_rasters_pixels() {
    use engine_common::ClockEventKind;
    let dt = Duration::from_nanos(16_666_667);
    let xmas_midnight = ClockReading::new(0, 0, 0)
        .unwrap()
        .with_date(scenario_clock::ClockDate::new(2026, 12, 25).unwrap());
    for viewport in [Viewport::new(800.0, 480.0), Viewport::new(1024.0, 768.0)] {
        let size = format!("{}x{}", viewport.width, viewport.height);
        let mut clock = face(
            viewport,
            ClockThemeChoice::Christmas,
            ClockTimeFormat::TwelveHour,
        );
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::set_reading(xmas_midnight)],
            Duration::ZERO,
        );
        // Grow a lit evergreen first so Santa sets the presents right beside it.
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::trigger_event(ClockEventKind::Evergreen)],
            Duration::ZERO,
        );
        for _ in 0..380 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        let (_, bare_pixels) = render(&clock, viewport);
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::preview_event(ClockEventKind::Santa)],
            Duration::ZERO,
        );
        // Step into Arriving (~4.5 s): Santa Duck striding across with his full velvet gift sack.
        for _ in 0..270 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        let (_, arriving_pixels) = render(&clock, viewport);
        save(&arriving_pixels, &format!("xmas-{size}-santa-arriving.png"));

        // Step into Presenting (~20.5 s): all gifts are down and Santa Duck is
        // admiring the pile beside the lit tree in his Santa hat & sack.
        for _ in 0..960 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        assert_eq!(clock.state.event_kind(), Some(ClockEventKind::Santa));
        assert!(clock.state.presents_count() >= 3);
        let (frames, pixels) = render(&clock, viewport);
        assert_eq!(frames, clock.render_frames(viewport));
        save(&pixels, &format!("xmas-{size}-santa-duck.png"));

        let w = pixels.width() as usize;
        let h = pixels.height() as usize;
        let floor_band = |img: &slint::SharedPixelBuffer<slint::Rgb8Pixel>,
                          pred: fn(&slint::Rgb8Pixel) -> bool| {
            img.as_slice()
                .iter()
                .enumerate()
                .filter(|&(i, p)| {
                    let row = i / w;
                    row > h * 65 / 100 && row < h * 92 / 100 && pred(p)
                })
                .count()
        };
        let is_duck = |p: &slint::Rgb8Pixel| p.r > 235 && p.g > 210 && p.b < 60;
        let is_santa_red = |p: &slint::Rgb8Pixel| p.r > 180 && p.g < 70 && p.b < 75;
        let is_hat_trim = |p: &slint::Rgb8Pixel| p.r > 230 && p.g > 230 && p.b > 230;
        assert!(
            floor_band(&pixels, is_duck) > floor_band(&bare_pixels, is_duck) + 30,
            "{size}: Santa duck body missing in floor band"
        );
        assert!(
            floor_band(&pixels, is_santa_red) > floor_band(&bare_pixels, is_santa_red) + 60,
            "{size}: Santa hat/sack/crimson wrap missing in floor band"
        );
        assert!(
            floor_band(&pixels, is_hat_trim) > floor_band(&bare_pixels, is_hat_trim) + 15,
            "{size}: white hat trim/ribbon missing in floor band"
        );

        // Finish Santa's visit and verify the wrapped presents stay on the floor.
        for _ in 0..500 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        assert_eq!(clock.state.event_kind(), None);
        assert_eq!(clock.state.presents_count(), 4);
        let (_, after_pixels) = render(&clock, viewport);
        save(&after_pixels, &format!("xmas-{size}-santa-presents.png"));
    }
}

#[test]
fn new_years_eve_countdown_year_reveal_and_fireworks_render_in_rasters_pixels() {
    use engine_common::ClockEventKind;
    let dt = Duration::from_nanos(16_666_667);
    let nye = ClockReading::new(23, 59, 50)
        .unwrap()
        .with_date(scenario_clock::ClockDate::new(2026, 12, 31).unwrap());
    for viewport in [Viewport::new(800.0, 480.0), Viewport::new(1024.0, 768.0)] {
        let size = format!("{}x{}", viewport.width, viewport.height);
        let mut clock = face(
            viewport,
            ClockThemeChoice::Normal,
            ClockTimeFormat::TwentyFourHour,
        );
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::set_reading(nye)],
            Duration::ZERO,
        );
        let (_, bare_pixels) = render(&clock, viewport);

        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::preview_event(ClockEventKind::NewYear)],
            Duration::ZERO,
        );
        // Step to countdown `3` (t = 7.15 s) to see the big centered glowing digit,
        // expanding champagne shockwave ring, and floor spark fountains!
        for _ in 0..428 {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        assert_eq!(clock.state.event_kind(), Some(ClockEventKind::NewYear));
        let (_, countdown_pixels) = render(&clock, viewport);
        save(&countdown_pixels, &format!("nye-{size}-countdown.png"));

        // Step across midnight, let both allied tanks shoot out every `2026`
        // block, roll `2027` solidly into gold, and burst the opening fireworks
        // fan (around show tick ~440–470).
        ClockScenario::step(
            &mut clock.state,
            &[ClockAction::set_reading(
                ClockReading::new(0, 0, 0)
                    .unwrap()
                    .with_date(scenario_clock::ClockDate::new(2027, 1, 1).unwrap()),
            )],
            Duration::ZERO,
        );
        for _ in 0..640 {
            ClockScenario::step(&mut clock.state, &[], dt);
            if clock.state.event_phase() == Some(scenario_clock::EventPhase::Presenting)
                && clock.state.phase_tick() >= 455
            {
                break;
            }
        }
        assert_eq!(clock.state.event_kind(), Some(ClockEventKind::NewYear));
        assert_eq!(
            clock.state.event_phase(),
            Some(scenario_clock::EventPhase::Presenting)
        );
        let (_, year_pixels) = render(&clock, viewport);
        save(&year_pixels, &format!("nye-{size}-2027-burst.png"));

        // Step into the 5-rocket grand finale climax (show tick >= 2290) with
        // live `00:00` digits already restored after the Marquee scroll.
        while clock.state.event_kind() == Some(ClockEventKind::NewYear)
            && clock.state.phase_tick() < 2310
        {
            ClockScenario::step(&mut clock.state, &[], dt);
        }
        assert_eq!(clock.state.event_kind(), Some(ClockEventKind::NewYear));
        assert_eq!(
            clock.state.display().digits,
            [Some(0), Some(0), Some(0), Some(0)]
        );
        // Verify the underlying live segments actually rolled from 23:59 to 00:00
        // (i.e. all 4 middle horizontal segments are unlit for `00:00`).
        assert!(
            clock
                .state
                .segments()
                .iter()
                .filter(|s| s.id.kind == scenario_clock::SegmentKind::Middle)
                .all(|s| !s.lit),
            "live segments must reflect 00:00 after the year reveal fades"
        );
        let (frames, finale_pixels) = render(&clock, viewport);
        assert_eq!(frames, clock.render_frames(viewport));
        save(&finale_pixels, &format!("nye-{size}-finale.png"));

        let gold_or_color = |img: &slint::SharedPixelBuffer<slint::Rgb8Pixel>| {
            img.as_slice()
                .iter()
                .filter(|p| {
                    (p.r > 210 && p.g > 170 && p.b < 185)
                        || (p.r > 200 && p.g < 90 && p.b < 110)
                        || (p.r > 130 && p.g < 110 && p.b > 190)
                        || (p.r < 90 && p.g > 190 && p.b > 90 && p.b < 170)
                })
                .count()
        };
        assert!(
            gold_or_color(&countdown_pixels) > gold_or_color(&bare_pixels) + 200,
            "{size}: countdown gold digits & pulse ring missing"
        );
        assert!(
            gold_or_color(&year_pixels) > gold_or_color(&bare_pixels) + 400,
            "{size}: 2027 champagne reveal & opening fireworks missing"
        );
        assert!(
            gold_or_color(&finale_pixels) > gold_or_color(&bare_pixels) + 200,
            "{size}: finale fireworks sparks missing"
        );
    }
}
