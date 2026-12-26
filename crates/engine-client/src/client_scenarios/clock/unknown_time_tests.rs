//! The Clock on a host whose time nobody vouches for (#257).
use super::capture::{render, save};
use super::*;
use engine_common::{ClockEventProfile, ClockFont, ClockLampMode, ClockTimeFormat};

const VIEWPORTS: [Viewport; 3] = [
    Viewport::new(800.0, 480.0),
    Viewport::new(1024.0, 768.0),
    Viewport::new(480.0, 800.0),
];

/// Normal's lit digits and its AM/PM mark.
const CYAN: [u8; 3] = [84, 240, 232];
const LABEL: [u8; 3] = [133, 184, 196];

fn settings(font: ClockFont, time_format: ClockTimeFormat) -> Settings {
    let mut settings = Settings::default();
    settings.clock.fonts.selected = font;
    settings.clock.time_format = time_format;
    settings.clock.show_date = true;
    settings.clock.event_profile = ClockEventProfile::Off;
    settings.clock.lamps = ClockLampMode::Steady;
    settings
}

/// Where the pixels near `color` are, each channel within `slack` of it, as
/// their count and bounding box `[left, top, right, bottom]`.
fn near(
    pixels: &slint::SharedPixelBuffer<slint::Rgb8Pixel>,
    color: [u8; 3],
    slack: u8,
) -> (usize, [u32; 4]) {
    let width = pixels.width();
    let mut count = 0;
    let mut bounds = [u32::MAX, u32::MAX, 0, 0];
    for (index, p) in pixels.as_slice().iter().enumerate() {
        if [p.r, p.g, p.b]
            .iter()
            .zip(color)
            .all(|(&have, want)| have.abs_diff(want) <= slack)
        {
            let (x, y) = (index as u32 % width, index as u32 / width);
            count += 1;
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
    }
    (count, bounds)
}

#[test]
fn a_clock_without_a_trusted_time_starts_on_dashes_and_reports_no_time() {
    let settings = settings(ClockFont::Classic, ClockTimeFormat::TwelveHour);
    let mut scenario = live(
        17,
        &settings,
        Viewport::new(800.0, 480.0),
        ScenarioStartMode::Normal,
        TimeSource::Unknown,
    );
    assert!(scenario.state.time_unknown());
    assert_eq!(scenario.state.reading(), None);
    let report = scenario.clock_state().unwrap();
    assert!(report.time_unknown);
    assert_eq!(
        (report.reading, report.date, report.date_label),
        (None, None, None)
    );
    assert_eq!(report.display_digits, [None; 4]);
    // Saying it again says nothing new.
    assert!(scenario.actions_for_now().is_empty());

    // Once the time is vouched for, the next tick carries the host's reading.
    scenario.time = TimeSource::Host;
    let actions = scenario.actions_for_now();
    assert!(matches!(
        actions.as_slice(),
        [action] if matches!(ClockAction::decode(action), Some(ClockAction::SetReading(_)))
    ));
    ClockScenario::step(&mut scenario.state, &actions, Duration::ZERO);
    let report = scenario.clock_state().unwrap();
    assert!(!report.time_unknown);
    assert!(report.reading.is_some() && report.date_label.is_some());
    assert!(report.display_digits.iter().any(Option::is_some));

    // And when it no longer is, the next tick takes it away again.
    scenario.time = TimeSource::Unknown;
    assert_eq!(
        scenario.actions_for_now(),
        vec![ClockAction::set_time_unknown()]
    );
    assert!(scenario.actions_for_now().is_empty());
}

/// The pause menu tells the time now as the face does: in its format, from
/// its own source, and as `--:--` while nobody vouches for the time (#410).
#[test]
fn the_menu_tells_the_time_its_source_vouches_for_in_the_faces_format() {
    for (format, hour, minute, told) in [
        (ClockTimeFormat::TwentyFourHour, 14, 5, "14:05"),
        (ClockTimeFormat::TwentyFourHour, 0, 0, "00:00"),
        (ClockTimeFormat::TwelveHour, 14, 5, "2:05 PM"),
        (ClockTimeFormat::TwelveHour, 0, 30, "12:30 AM"),
        (ClockTimeFormat::TwelveHour, 12, 0, "12:00 PM"),
    ] {
        let reading = ClockReading::new(hour, minute, 0).unwrap();
        assert_eq!(reading.time_label(format), told);
    }
    let settings = settings(ClockFont::Classic, ClockTimeFormat::TwelveHour);
    let mut scenario = live(
        17,
        &settings,
        Viewport::new(800.0, 480.0),
        ScenarioStartMode::Normal,
        TimeSource::Unknown,
    );
    assert_eq!(scenario.clock_menu_time().as_deref(), Some("--:--"));
    // Once the host's time is vouched for, the menu tells it, as 2:05 PM.
    scenario.time = TimeSource::Host;
    let told = scenario.clock_menu_time().unwrap();
    let (time, meridiem) = told.split_once(' ').unwrap();
    let (hour, minute) = time.split_once(':').unwrap();
    assert!(["AM", "PM"].contains(&meridiem), "{told}");
    assert!((1..=12).contains(&hour.parse::<u8>().unwrap()), "{told}");
    assert!(
        minute.len() == 2 && minute.parse::<u8>().unwrap() < 60,
        "{told}"
    );
}

#[test]
fn a_paused_calendar_tracks_midnight_settings_and_source_loss_without_aging() {
    use engine_common::{ClockEventKind::Calendar, ClockWeekStart};
    use std::sync::{Arc, Mutex};

    let now = ClockReading::new(23, 59, 59)
        .unwrap()
        .with_date(ClockDate::new(2024, 9, 30).unwrap());
    let time = Arc::new(Mutex::new(Some(now)));
    let settings = settings(ClockFont::Classic, ClockTimeFormat::TwelveHour);
    let mut clock = live(
        186,
        &settings,
        VIEWPORTS[0],
        ScenarioStartMode::Normal,
        TimeSource::Scripted(time.clone()),
    );
    clock.trigger_clock_event(Calendar);
    for _ in 0..95 {
        ClockScenario::step(&mut clock.state, &[], std::time::Duration::from_millis(16));
    }
    let initial = clock.clock_state().unwrap();
    let held = initial.calendar.unwrap();
    assert_eq!(
        (held.ticks, held.today_index, held.time.as_str()),
        (95, 35, "11:59 PM")
    );
    let midnight = ClockReading::new(0, 0, 0).unwrap();
    *time.lock().unwrap() = Some(midnight.with_date(ClockDate::new(2024, 10, 1).unwrap()));
    clock.refresh_paused_calendar();
    let today = clock.clock_state().unwrap().calendar.unwrap();
    assert_eq!(
        (today.ticks, today.date, today.time.as_str()),
        (95, [2024, 10, 1], "12:00 AM")
    );
    assert_eq!(today.today_index, 1);
    let mut changed = initial.settings;
    changed.week_start = ClockWeekStart::Sunday;
    changed.time_format = ClockTimeFormat::TwentyFourHour;
    clock.configure_clock(changed);
    clock.set_viewport(VIEWPORTS[2]);
    let latest = clock.clock_state().unwrap();
    let current = latest.calendar.unwrap();
    assert_eq!(
        (current.ticks, current.today_index, current.time.as_str()),
        (95, 2, "00:00")
    );
    assert_eq!(latest.event_id, initial.event_id);
    assert_eq!(latest.simulation_tick, initial.simulation_tick);
    *time.lock().unwrap() = None;
    clock.refresh_paused_calendar();
    let lost = clock.clock_state().unwrap();
    assert!(lost.calendar.is_none() && lost.date.is_none() && lost.time_unknown);
    assert_eq!(lost.simulation_tick, initial.simulation_tick);
    assert!(
        lost.events
            .iter()
            .any(|e| e.kind == Calendar && e.blocked_by_unknown_time)
    );

    *time.lock().unwrap() = Some(midnight);
    clock.configure_clock(changed);
    let partial = clock.clock_state().unwrap();
    assert!(partial.calendar.is_none() && !partial.time_unknown);
    assert!(partial.events.iter().any(|e| e.kind == Calendar
        && e.blocked_by_calendar == Some(engine_common::ClockCalendarBlock::NoDate)));
}

/// While the Clock is paused, its menu tells the time now as the face would:
/// through the minute's turn, the day's and a correction back, and as `--:--`
/// while nobody vouches for the time. The paused face keeps the time it last
/// showed, and resumed, it takes the time now in one step (#411).
#[test]
fn the_menu_follows_the_time_while_the_paused_face_keeps_its_own() {
    use std::sync::{Arc, Mutex};
    let at = |hour, minute, day| {
        let date = ClockDate::new(2026, 12, day).unwrap();
        Some(ClockReading::new(hour, minute, 0).unwrap().with_date(date))
    };
    let time = Arc::new(Mutex::new(at(12, 34, 24)));
    let settings = settings(ClockFont::Classic, ClockTimeFormat::TwentyFourHour);
    let mut scenario = live(
        17,
        &settings,
        Viewport::new(800.0, 480.0),
        ScenarioStartMode::Normal,
        TimeSource::Scripted(Arc::clone(&time)),
    );
    let shown = scenario.state.reading();
    assert_eq!(shown, at(12, 34, 24));
    assert_eq!(scenario.clock_menu_time().as_deref(), Some("12:34"));
    // Paused, the Clock takes no steps, and its menu still reads the time.
    for (now, told) in [
        (at(12, 35, 24), "12:35"),
        (at(0, 0, 25), "00:00"),
        (at(23, 50, 24), "23:50"),
        (None, "--:--"),
        (at(12, 40, 24), "12:40"),
    ] {
        *time.lock().unwrap() = now;
        assert_eq!(scenario.clock_menu_time().as_deref(), Some(told));
        assert_eq!(scenario.state.reading(), shown);
    }
    // However much time passed, play resumes on the time now, in one step.
    let actions = scenario.actions_for_now();
    assert_eq!(
        actions,
        vec![ClockAction::set_reading(at(12, 40, 24).unwrap())]
    );
    ClockScenario::step(&mut scenario.state, &actions, Duration::ZERO);
    assert_eq!(scenario.state.reading(), at(12, 40, 24));
    assert!(scenario.actions_for_now().is_empty());
}

#[test]
fn every_face_draws_its_dashes_in_the_rasters_pixels() {
    for viewport in VIEWPORTS {
        let size = format!("{}x{}", viewport.width, viewport.height);
        for font in ClockFont::ALL {
            let context = format!("{size} {font:?}");
            let twelve = settings(font, ClockTimeFormat::TwelveHour);
            let unknown = live(
                7,
                &twelve,
                viewport,
                ScenarioStartMode::Normal,
                TimeSource::Unknown,
            );
            let (_, dashes) = render(&unknown, viewport);
            save(
                &dashes,
                &format!("unknown-time-{size}-{}.png", font.label().to_lowercase()),
            );
            let mut known = live(
                7,
                &twelve,
                viewport,
                ScenarioStartMode::Normal,
                TimeSource::Host,
            );
            // 10:08 PM lights every bar of the 0 and the 8.
            let reading = ClockReading::new(22, 8, 0).unwrap();
            ClockScenario::step(
                &mut known.state,
                &[ClockAction::set_reading(reading)],
                Duration::ZERO,
            );
            let (_, digits) = render(&known, viewport);

            // The lit face is one thin band across the middle of the digits,
            // where the time's face stands nine cells tall.
            let (lit, [left, top, right, bottom]) = near(&dashes, CYAN, 24);
            let (digit_lit, [_, digit_top, _, digit_bottom]) = near(&digits, CYAN, 24);
            assert!(lit > 50, "{context}: {lit} lit pixels");
            assert!(digit_lit > 2 * lit, "{context}: {digit_lit} against {lit}");
            let (band, face) = (bottom - top, digit_bottom - digit_top);
            assert!(
                2 * band < face,
                "{context}: a band {band} high in a face {face} high"
            );
            assert!(
                (top + bottom).abs_diff(digit_top + digit_bottom) < face / 4,
                "{context}: the band is off the middle of the digits"
            );
            assert!(5 * band < right - left, "{context}: not a band");
            // No AM/PM, even in the 12-hour format.
            assert!(near(&digits, LABEL, 12).0 > 20, "{context}");
            assert_eq!(near(&dashes, LABEL, 12).0, 0, "{context}");
        }
    }
}
