//! Deterministic tests for Clock Bedtime mode: warm Dim nightlight rendering,
//! Quiet Nights event suppression, midnight rollover, morning wake, startup in
//! Bedtime hours, and unknown-time readability (#1283).

use std::time::Duration;

use engine_common::{
    Action, ClockBedtimeMode, ClockBedtimeSettings, ClockEventKind, ClockEventProfile, ClockEvents,
    ClockSettings, RenderColor, RenderPrimitive, Scenario,
};

use crate::{
    CLOCK_ACTION_CONFIGURE, ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario,
    ClockState, DuckTraveler, FIXED_HZ, RemoteChessVisit, chess::Bird,
};

fn dt() -> Duration {
    Duration::from_secs(1) / FIXED_HZ
}

fn reading(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> ClockReading {
    ClockReading::new(hour, minute, second)
        .unwrap()
        .with_date(ClockDate::new(year, month, day).unwrap())
}

fn bedtime_clock(
    mode: ClockBedtimeMode,
    start_minute: u16,
    end_minute: u16,
    quiet_nights: bool,
    profile: ClockEventProfile,
    events: ClockEvents,
    initial: ClockReading,
) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            event_profile: profile,
            events,
            bedtime: ClockBedtimeSettings {
                mode,
                start_minute,
                end_minute,
                quiet_nights,
            },
            ..ClockConfig::default()
        },
        42,
    );
    ClockScenario::step(&mut state, &[ClockAction::set_reading(initial)], dt());
    state
}

fn all_colors(frame: &engine_common::RenderFrame) -> Vec<(i32, RenderColor)> {
    let mut colors = Vec::new();
    for layer in &frame.layers {
        for prim in &layer.primitives {
            match prim {
                RenderPrimitive::Circle(c) => {
                    if let Some(fill) = c.fill {
                        colors.push((layer.z, fill.color));
                    }
                    if let Some(stroke) = c.stroke {
                        colors.push((layer.z, stroke.color));
                    }
                }
                RenderPrimitive::Polygon(p) => {
                    if let Some(fill) = p.fill {
                        colors.push((layer.z, fill.color));
                    }
                    if let Some(stroke) = p.stroke {
                        colors.push((layer.z, stroke.color));
                    }
                }
                RenderPrimitive::Line(l) => colors.push((layer.z, l.stroke.color)),
                RenderPrimitive::Text(t) => colors.push((layer.z, t.color)),
            }
        }
    }
    colors
}

#[test]
fn bedtime_dim_palette_is_warm_low_luminance_legible_and_dims_lamps_early() {
    let night_early = reading(2026, 7, 4, 20, 15, 0);
    let dim = bedtime_clock(
        ClockBedtimeMode::Dim,
        20 * 60,
        7 * 60,
        true,
        ClockEventProfile::Off,
        ClockEvents::default(),
        night_early,
    );
    assert!(dim.bedtime_active());
    assert!(dim.bedtime_dim_active());
    // Corner lamps dim right at 20:15 even though ordinary lamp dusk starts at 22:00.
    assert!(
        (dim.lamp_output() - crate::lamps::light::NIGHT_OUTPUT).abs() < 1e-6,
        "expected NIGHT_OUTPUT during early bedtime, got {}",
        dim.lamp_output()
    );

    let dim_frame = ClockScenario::render_frame(&dim);
    let dim_colors = all_colors(&dim_frame);
    assert!(!dim_colors.is_empty());

    let mut max_r = 0.0f32;
    let mut max_g = 0.0f32;
    let mut max_b = 0.0f32;
    let mut active_digit_r = 0.0f32;
    let mut background_r = 1.0f32;
    for (z, color) in dim_colors {
        max_r = max_r.max(color.r);
        max_g = max_g.max(color.g);
        max_b = max_b.max(color.b);
        assert!(
            color.r <= 0.46 && color.g <= 0.21 && color.b <= 0.06,
            "bedtime dim color too bright or blue: {color:?} on layer {z}"
        );
        if z == crate::render::ACTIVE_CELL_LAYER && color.a > 0.5 {
            active_digit_r = active_digit_r.max(color.r);
            assert!(
                color.r > color.g && color.g > color.b,
                "active digit should stay warm amber: {color:?}"
            );
        }
        if z == 0 {
            background_r = background_r.min(color.r);
        }
    }
    assert!(
        active_digit_r > background_r * 10.0,
        "digits must stay clearly legible over dark background: digit_r={active_digit_r} bg_r={background_r}"
    );
    assert!(max_r > max_g && max_g > max_b);

    // Ordinary daytime frame (bedtime Off) stays brighter with full cyan blue channel.
    let day = bedtime_clock(
        ClockBedtimeMode::Off,
        20 * 60,
        7 * 60,
        true,
        ClockEventProfile::Off,
        ClockEvents::default(),
        night_early,
    );
    assert!(!day.bedtime_active());
    let day_max_b = all_colors(&ClockScenario::render_frame(&day))
        .into_iter()
        .map(|(_, c)| c.b)
        .fold(0.0f32, f32::max);
    assert!(
        day_max_b > 0.5,
        "ordinary cyan digits should keep blue channel"
    );
}

#[test]
fn bedtime_rollover_morning_wake_startup_and_unknown_time() {
    // Booting directly during bedtime hours with usable time activates Bedtime immediately.
    let mut state = bedtime_clock(
        ClockBedtimeMode::ScreenOff,
        20 * 60,
        7 * 60,
        true,
        ClockEventProfile::Off,
        ClockEvents::default(),
        reading(2026, 7, 4, 23, 30, 0),
    );
    assert!(state.bedtime_active());
    assert_eq!(state.bedtime_mode(), ClockBedtimeMode::ScreenOff);

    // Stays active across midnight (23:59 -> 00:00 -> 06:59).
    for (day, h, m) in [(4, 23, 59), (5, 0, 0), (5, 6, 59)] {
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(reading(2026, 7, day, h, m, 0))],
            dt(),
        );
        assert!(state.bedtime_active(), "expected active at {h:02}:{m:02}");
    }

    // Wakes cleanly at 07:00 into normal daytime brightness.
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(reading(2026, 7, 5, 7, 0, 0))],
        dt(),
    );
    assert!(!state.bedtime_active());

    // Re-enters bedtime at 20:00, then loses trusted time -> stays awake/visible for `--:--`.
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(reading(2026, 7, 5, 20, 0, 0))],
        dt(),
    );
    assert!(state.bedtime_active());
    ClockScenario::step(&mut state, &[ClockAction::set_time_unknown()], dt());
    assert!(state.time_unknown());
    assert!(!state.bedtime_active());
    assert!(!state.bedtime_quiet_active());
}

#[test]
fn quiet_nights_suppresses_loud_automatic_events_and_allows_optional_night_sky_and_daytime() {
    // 1. With Night Sky disabled, zero automatic events fire during Bedtime
    //    (including minute-change DigitSlide and New Year's Eve fireworks!).
    let mut events_no_sky = ClockEvents::default();
    events_no_sky.night_sky = false;
    let mut quiet = bedtime_clock(
        ClockBedtimeMode::Dim,
        20 * 60,
        7 * 60,
        true,
        ClockEventProfile::Demo,
        events_no_sky,
        reading(2026, 12, 31, 23, 59, 45),
    );
    assert!(quiet.bedtime_quiet_active());
    // Unsolicited remote visits are also refused while Quiet Nights is active.
    assert!(!quiet.can_admit_visiting_duck());
    assert!(!quiet.admit_visiting_duck(DuckTraveler {
        visit_id: 1,
        home: "other-clock".into(),
        from: "other-clock".into(),
        returning: false,
        exited_right: true,
        profile: engine_common::ClockDuckJumpProfile::default(),
        scarf: 0,
    }));
    assert!(!quiet.admit_remote_chess_visit(RemoteChessVisit {
        match_id: 7,
        duck_white: true,
        expected_actions: 0,
        local_bird: Bird::Crow,
        peer: "other-clock".into(),
        peer_scarf: 0,
        require_enabled: true,
    }));

    for tick in 0..(25 * FIXED_HZ as u64) {
        let total_sec = 45 + (tick / u64::from(FIXED_HZ));
        let (year, month, day, hour, minute, second) = if total_sec < 60 {
            (2026, 12, 31, 23, 59, total_sec as u8)
        } else {
            (2027, 1, 1, 0, 0, (total_sec - 60) as u8)
        };
        ClockScenario::step(
            &mut quiet,
            &[ClockAction::set_reading(reading(
                year, month, day, hour, minute, second,
            ))],
            dt(),
        );
        assert_eq!(
            quiet.event_kind(),
            None,
            "no loud automatic event should fire during quiet nights (tick {tick})"
        );
    }

    // 2. With Night Sky enabled, ONLY Night Sky can run automatically at night.
    let mut with_sky = bedtime_clock(
        ClockBedtimeMode::Dim,
        20 * 60,
        7 * 60,
        true,
        ClockEventProfile::Demo,
        ClockEvents::default(),
        reading(2026, 7, 4, 22, 30, 0),
    );
    let mut saw_night_sky = false;
    for _ in 0..(25 * FIXED_HZ as u64) {
        ClockScenario::step(&mut with_sky, &[], dt());
        if let Some(kind) = with_sky.event_kind() {
            assert_eq!(
                kind,
                ClockEventKind::NightSky,
                "quiet nights must allow only gentle Night Sky, got {kind:?}"
            );
            saw_night_sky = true;
        }
    }
    assert!(
        saw_night_sky,
        "expected gentle Night Sky to remain eligible during quiet nights when enabled"
    );

    // 3. Once daytime arrives (07:30), ordinary automatic events resume cleanly.
    ClockScenario::step(
        &mut quiet,
        &[ClockAction::set_reading(reading(2027, 1, 1, 7, 30, 0))],
        dt(),
    );
    assert!(!quiet.bedtime_quiet_active());
    let mut saw_daytime_event = false;
    for _ in 0..(20 * FIXED_HZ as u64) {
        ClockScenario::step(&mut quiet, &[], dt());
        if quiet.event_kind().is_some() {
            saw_daytime_event = true;
            break;
        }
    }
    assert!(
        saw_daytime_event,
        "normal automatic events should resume during daytime hours"
    );
}

#[test]
fn configure_action_round_trips_bedtime_settings_and_rejects_invalid_bytes() {
    let settings = ClockSettings {
        bedtime: ClockBedtimeSettings {
            mode: ClockBedtimeMode::ScreenOff,
            start_minute: 21 * 60 + 30,
            end_minute: 6 * 60 + 30,
            quiet_nights: false,
        },
        ..ClockSettings::default()
    };
    let encoded = ClockAction::configure(settings);
    let decoded = ClockAction::decode(&encoded).expect("valid configure action");
    assert_eq!(decoded, ClockAction::Configure(settings));

    // Reject out-of-range mode, quiet_nights, start_minute, or end_minute bytes.
    let Action::Scenario { payload, .. } = encoded else {
        panic!("expected scenario action");
    };
    for (idx, bad_val) in [(24usize, 3u8), (25, 2), (27, 0x06), (29, 0x06)] {
        let mut corrupt = payload.clone();
        corrupt[idx] = bad_val;
        assert_eq!(
            ClockAction::decode(&Action::scenario(CLOCK_ACTION_CONFIGURE, corrupt)),
            None,
            "byte {idx}={bad_val:#x} must be rejected"
        );
    }
}
