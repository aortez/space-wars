use super::*;
use crate::input::{GameKey, GamepadSeatInput};
use engine_common::ClockEventProfile;

mod autonomous;
mod falling;
mod join;
mod ledges;
mod meltdown;
mod movement;
mod takeover;

fn scenario(viewport: Viewport) -> ClockClientScenario {
    let mut state = ClockScenario::init(
        ClockConfig {
            // Steady lamps, which never change a frame on their own.
            lamps: engine_common::ClockLampMode::Steady,
            aspect_ratio: viewport.aspect_ratio(),
            event_profile: ClockEventProfile::Off,
            ..Default::default()
        },
        42,
    );
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(12, 34, 56).unwrap(),
        )],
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

fn step(scenario: &mut ClockClientScenario, input: &mut ClientInput) {
    let actions = scenario.map_input(input, false);
    scenario.step(&actions, Duration::from_nanos(16_666_667));
}

#[test]
fn player_input_needs_neutral_after_spawn_clear_and_new_session_and_respects_seats() {
    let mut scenario = scenario(Viewport::new(800.0, 480.0));
    let (input, gamepads) = crate::input::new_shared_input();
    let pad = |axis, jump| GamepadSeatInput {
        connected: true,
        left_stick_x: axis,
        east: jump,
        ..Default::default()
    };
    gamepads.borrow_mut().set_seat(1, pad(1.0, true));
    input.borrow_mut().request_clock_player_duck(2);
    step(&mut scenario, &mut input.borrow_mut());
    for _ in 0..60 {
        step(&mut scenario, &mut input.borrow_mut());
    }
    let current = scenario.state.player_duck_state().unwrap();
    assert_eq!(current.player, 2);
    assert_eq!(current.move_milli, 0);
    assert_eq!(current.duck.jumps, 0);
    gamepads.borrow_mut().set_seat(1, pad(0.0, false));
    step(&mut scenario, &mut input.borrow_mut());
    input.borrow_mut().press(GameKey::NesRight);
    gamepads.borrow_mut().set_seat(0, pad(1.0, true));
    step(&mut scenario, &mut input.borrow_mut());
    assert_eq!(
        scenario.state.player_duck_state().unwrap().move_milli,
        0,
        "P1 does not steer P2"
    );
    gamepads.borrow_mut().set_seat(1, pad(-1.0, true));
    step(&mut scenario, &mut input.borrow_mut());
    let current = scenario.state.player_duck_state().unwrap();
    assert_eq!(current.move_milli, -1000);
    assert_eq!(current.duck.jumps, 1, "Picade East jumps");
    input.borrow_mut().clear();
    step(&mut scenario, &mut input.borrow_mut());
    assert_eq!(scenario.state.player_duck_state().unwrap().move_milli, 0);
    assert!(!scenario.state.player_duck_state().unwrap().jump_held);
    gamepads.borrow_mut().disconnect_seat(1);
    step(&mut scenario, &mut input.borrow_mut());
    assert_eq!(scenario.state.player_duck_state().unwrap().move_milli, 0);
    scenario.state.set_aspect_ratio(0.6);
    input.borrow_mut().request_clock_player_duck(2);
    gamepads.borrow_mut().set_seat(1, pad(1.0, true));
    step(&mut scenario, &mut input.borrow_mut());
    step(&mut scenario, &mut input.borrow_mut());
    let new_visit = scenario.state.player_duck_state().unwrap();
    assert_ne!(new_visit.session_id, current.session_id);
    assert_eq!(new_visit.move_milli, 0);
    assert!(!new_visit.jump_held);
}

#[test]
fn player_duck_is_observable_and_renders_through_both_production_adapters() {
    use crate::thruster_visual_tests::{raster, svg, write_png};
    use engine_common::ClockEventKind;
    let output = std::env::var_os("SPACEWARS_CLOCK_PLAYER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("picade", Viewport::new(1024.0, 768.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ] {
        let mut scenario = scenario(viewport);
        scenario.step(&[ClockAction::toggle_player_duck(1)], Duration::ZERO);
        for _ in 0..90 {
            scenario.step(&[], Duration::from_nanos(16_666_667));
        }
        let current = scenario.clock_state().unwrap();
        assert_eq!(current.event_kind, None);
        assert!(!current.automatic_events_suspended);
        assert_eq!(current.player_duck.unwrap().player, 1);
        assert!(current.duck.is_none());
        assert!(current.can_trigger);
        assert_eq!(
            current
                .events
                .iter()
                .filter(|event| event.blocked_by_player)
                .map(|event| event.kind)
                .collect::<Vec<_>>(),
            [
                ClockEventKind::Duck,
                ClockEventKind::Tanks,
                ClockEventKind::Chess,
                ClockEventKind::Cocoa,
                ClockEventKind::Life,
                ClockEventKind::Santa,
                ClockEventKind::CountingSheep,
                ClockEventKind::Calendar,
            ]
        );
        assert!(current.body_count <= 10 && current.collider_count <= 10);
        let frames = scenario.render_frames(viewport);
        let pixels = raster(&frames[0], viewport);
        let vector = svg(&frames[0], viewport);
        assert!(!vector.contains("NaN") && !vector.contains("inf"));
        // Text is composited by Slint over the raster image. The geometry-only
        // SVG exporter omits text, so inspect the text overlay directly.
        assert!(
            crate::render::raster_text_overlay(&frames, viewport, scenario.frame_layout())
                .iter()
                .any(|item| item.text == "P1 DUCK")
        );
        assert_eq!(pixels.width(), viewport.width as u32);
        assert!(
            pixels
                .as_slice()
                .iter()
                .any(|p| p.r > 230 && p.g > 130 && p.b < 100),
            "visible duck/course"
        );
        if let Some(output) = &output {
            write_png(&output.join(format!("player-duck-{name}.png")), &pixels);
            std::fs::write(output.join(format!("player-duck-{name}.svg")), vector).unwrap();
        }
    }
}

#[test]
fn visual_events_leave_the_player_and_course_visible_in_all_layouts() {
    use crate::thruster_visual_tests::{raster, write_png};
    use engine_common::ClockEventKind;
    let output = std::env::var_os("SPACEWARS_CLOCK_PLAYER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("picade", Viewport::new(1024.0, 768.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ] {
        for event in [
            ClockEventKind::ColorCycle,
            ClockEventKind::Marquee,
            ClockEventKind::DigitSlide,
        ] {
            let mut baseline = scenario(viewport);
            let mut composed = scenario(viewport);
            for scene in [&mut baseline, &mut composed] {
                scene.step(&[ClockAction::toggle_player_duck(1)], Duration::ZERO);
                for _ in 0..90 {
                    scene.step(&[], Duration::from_nanos(16_666_667));
                }
            }
            composed.step(&[ClockAction::preview_event(event)], Duration::ZERO);
            for _ in 0..if event == ClockEventKind::DigitSlide {
                24
            } else {
                120
            } {
                for scene in [&mut baseline, &mut composed] {
                    scene.step(&[], Duration::from_nanos(16_666_667));
                }
            }
            assert_eq!(composed.state.event_kind(), Some(event));
            assert_eq!(
                composed.state.player_duck_state(),
                baseline.state.player_duck_state()
            );
            let frames = composed.render_frames(viewport);
            assert!(
                crate::render::raster_text_overlay(&frames, viewport, composed.frame_layout())
                    .iter()
                    .any(|item| item.text == "P1 DUCK")
            );
            let pixels = raster(&frames[0], viewport);
            let reference = raster(&baseline.render_frames(viewport)[0], viewport);
            let lower = (pixels.width() * (pixels.height() * 3 / 4)) as usize;
            for (offset, (actual, expected)) in pixels.as_slice()[lower..]
                .iter()
                .zip(&reference.as_slice()[lower..])
                .enumerate()
            {
                // A moving marquee may illuminate the previously dark area
                // above the course. Solid scenery and the duck stay identical.
                if *expected == slint::Rgb8Pixel::new(5, 6, 14) {
                    assert!(
                        actual
                            .r
                            .abs_diff(expected.r)
                            .max(actual.g.abs_diff(expected.g))
                            .max(actual.b.abs_diff(expected.b))
                            <= 24,
                        "unexpected foreground at pixel {} under {event:?} on {name}",
                        lower + offset
                    );
                } else {
                    assert_eq!(
                        actual,
                        expected,
                        "player/course changed at pixel {} under {event:?} on {name}",
                        lower + offset
                    );
                }
            }
            if let Some(output) = &output {
                write_png(
                    &output.join(format!("player-duck-{name}-{event:?}.png")),
                    &pixels,
                );
            }
        }
    }
}

#[test]
fn rain_and_player_share_a_visible_course_in_all_layouts() {
    use crate::thruster_visual_tests::{raster, svg, write_png};
    use engine_common::{ClockEventKind, ClockRainAmount};
    let output = std::env::var_os("SPACEWARS_CLOCK_PLAYER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("picade", Viewport::new(1024.0, 768.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ] {
        let mut scene = scenario(viewport);
        let mut settings = scene.state.settings();
        settings.rain_amount = ClockRainAmount::Heavy;
        scene.step(
            &[
                ClockAction::configure(settings),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..90 {
            scene.step(&[], Duration::from_nanos(16_666_667));
        }
        let current = scene.state.player_duck_state().unwrap();
        let target = current.duck.position_milli.unwrap()[0] as f32 / 1000.0;
        scene.step(
            &[ClockAction::preview_event(ClockEventKind::Rain)],
            Duration::ZERO,
        );
        for tick in 1..=900 {
            let p = scene.state.player_duck_state().unwrap();
            let x = p.duck.position_milli.unwrap()[0] as f32 / 1000.0;
            let vx = p.velocity_milli.unwrap()[0] as f32 / 1000.0;
            let axis = (((target - x) * 0.05 - vx * 0.03).clamp(-1.0, 1.0) * 1000.0) as i16;
            scene.step(
                &[ClockAction::player_duck_input(
                    scenario_clock::ClockDuckInput {
                        session_id: current.session_id,
                        player: 1,
                        move_milli: axis,
                        jump: false,
                        run: false,
                        dive: false,
                    },
                )],
                Duration::from_nanos(16_666_667),
            );
            if tick != 300 && tick != 900 {
                continue;
            }
            let state = scene.clock_state().unwrap();
            assert_eq!(state.player_duck.unwrap().session_id, current.session_id);
            assert!(state.rain.unwrap().duck_course);
            assert!(state.body_count <= 10);
            let frames = scene.render_frames(viewport);
            assert_eq!(frames, scene.render_frames(viewport));
            let pixels = raster(&frames[0], viewport);
            assert!(
                pixels
                    .as_slice()
                    .iter()
                    .any(|p| p.r > 230 && p.g > 180 && p.b < 50)
            );
            if let Some(output) = &output {
                write_png(
                    &output.join(format!("player-rain-{name}-{tick}.png")),
                    &pixels,
                );
                std::fs::write(
                    output.join(format!("player-rain-{name}-{tick}.svg")),
                    svg(&frames[0], viewport),
                )
                .unwrap();
            }
        }
        scene.step(&[ClockAction::toggle_player_duck(1)], Duration::ZERO);
        for _ in 0..30 {
            scene.step(&[], Duration::from_nanos(16_666_667));
        }
        assert!(scene.state.player_duck_state().is_none());
        assert!(scene.state.rain_state().unwrap().duck_course);
        let frames = scene.render_frames(viewport);
        if let Some(output) = &output {
            write_png(
                &output.join(format!("rain-course-{name}-after-exit.png")),
                &raster(&frames[0], viewport),
            );
        }
    }
}

#[test]
fn player_joins_live_rain_and_keeps_visible_panels_through_cleanup_in_all_layouts() {
    use crate::thruster_visual_tests::{raster, svg, write_png};
    use engine_common::{ClockEventKind, ClockRainAmount, ClockRainDuckPhase};
    let output = std::env::var_os("SPACEWARS_CLOCK_PLAYER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("picade", Viewport::new(1024.0, 768.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ] {
        let mut scene = scenario(viewport);
        let mut settings = scene.state.settings();
        settings.rain_amount = ClockRainAmount::Heavy;
        settings.events.slot_machine = false;
        scene.step(
            &[
                ClockAction::configure(settings),
                ClockAction::preview_event(ClockEventKind::Rain),
            ],
            Duration::ZERO,
        );
        for _ in 0..1200 {
            scene.step(&[], Duration::from_nanos(16_666_667));
            if scene.state.rain_state().unwrap().duck_phase == ClockRainDuckPhase::Floating {
                break;
            }
        }
        assert_eq!(
            scene.state.rain_state().unwrap().duck_phase,
            ClockRainDuckPhase::Floating
        );
        let id = scene.state.event_id();
        scene.step(&[ClockAction::toggle_player_duck(1)], Duration::ZERO);
        assert_eq!(scene.state.event_id(), id);
        let current = scene.state.player_duck_state().unwrap();
        let target = current.duck.position_milli.unwrap()[0] as f32 / 1000.0;
        for tick in 0..=960 {
            let p = scene.state.player_duck_state().unwrap();
            let x = p.duck.position_milli.unwrap()[0] as f32 / 1000.0;
            let vx = p.velocity_milli.unwrap()[0] as f32 / 1000.0;
            let axis = (((target - x) * 0.05 - vx * 0.03).clamp(-1.0, 1.0) * 1000.0) as i16;
            scene.step(
                &[ClockAction::player_duck_input(
                    scenario_clock::ClockDuckInput {
                        session_id: current.session_id,
                        player: 1,
                        move_milli: axis,
                        jump: false,
                        run: false,
                        dive: false,
                    },
                )],
                Duration::from_nanos(16_666_667),
            );
            if tick == 720 {
                scene.step(
                    &[ClockAction::preview_event(ClockEventKind::Marquee)],
                    Duration::ZERO,
                );
            }
            if ![0, 300, 719, 960].contains(&tick) {
                continue;
            }
            let state = scene.clock_state().unwrap();
            let player = state.player_duck.unwrap();
            assert_eq!(player.session_id, current.session_id);
            assert!(player.floor_open_milli.is_some());
            let flaps = player
                .duck
                .flaps
                .iter()
                .filter(|f| f.body_id.is_some())
                .count();
            assert_eq!(
                (state.body_count, state.collider_count),
                (5 + flaps, 5 + flaps)
            );
            if let Some(rain) = state.rain {
                assert!(rain.duck_joined && !rain.duck_course);
                assert_eq!(rain.duck_phase, ClockRainDuckPhase::HandedOff);
            }
            let frames = scene.render_frames(viewport);
            assert_eq!(frames, scene.render_frames(viewport));
            let pixels = raster(&frames[0], viewport);
            assert!(
                pixels
                    .as_slice()
                    .iter()
                    .any(|p| p.r > 230 && p.g > 180 && p.b < 50)
            );
            if let Some(output) = &output {
                write_png(
                    &output.join(format!("player-panels-{name}-{tick}.png")),
                    &pixels,
                );
                std::fs::write(
                    output.join(format!("player-panels-{name}-{tick}.svg")),
                    svg(&frames[0], viewport),
                )
                .unwrap();
            }
        }
    }
}

#[test]
fn player_duck_remains_visible_during_deep_snowpack() {
    use crate::thruster_visual_tests::raster;
    use engine_common::{ClockEventKind, ClockSnowAmount, ClockThemeChoice};
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("picade", Viewport::new(1024.0, 768.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ] {
        for join_during in [false, true] {
            let mut scene = scenario(viewport);
            let mut settings = scene.state.settings();
            settings.snow_amount = ClockSnowAmount::Deep;
            settings.theme = ClockThemeChoice::Normal;
            scene.step(&[ClockAction::configure(settings)], Duration::ZERO);
            if !join_during {
                scene.step(&[ClockAction::toggle_player_duck(1)], Duration::ZERO);
                for _ in 0..90 {
                    scene.step(&[], Duration::from_nanos(16_666_667));
                }
            }
            scene.step(
                &[ClockAction::preview_event(ClockEventKind::Snow)],
                Duration::ZERO,
            );
            assert_eq!(scene.state.event_kind(), Some(ClockEventKind::Snow));
            for t in 1..=1860 {
                if join_during && t == 1720 {
                    scene.step(&[ClockAction::toggle_player_duck(1)], Duration::ZERO);
                }
                scene.step(&[], Duration::from_nanos(16_666_667));
            }
            let snow = scene.state.snow_state().expect("deep snow active");
            assert!(
                snow.deep_drift && snow.peak_drift_milli > 15_000,
                "{name} join={join_during}: {snow:?}"
            );
            assert!(scene.state.player_duck_state().is_some());
            let frames = scene.render_frames(viewport);
            let img = raster(&frames[0], viewport);
            let yellow = img
                .as_slice()
                .iter()
                .filter(|p| p.r > 240 && p.g > 220 && p.b < 50)
                .count();
            assert!(
                yellow >= 15,
                "{name} join={join_during}: playable duck hidden by deep snowpack ({yellow} yellow px)"
            );
        }
    }
}

#[test]
fn player_crow_maps_continuous_stick_neutral_arming_flap_and_peck() {
    let mut scenario = scenario(Viewport::new(800.0, 480.0));
    let (input, gamepads) = crate::input::new_shared_input();
    let pad = |x, y, flap, peck| GamepadSeatInput {
        connected: true,
        left_stick_x: x,
        left_stick_y: y,
        east: flap,
        south: peck,
        ..Default::default()
    };
    // Held stick/button on spawn must stay muted until neutral is observed.
    gamepads.borrow_mut().set_seat(0, pad(0.8, 1.0, true, true));
    input.borrow_mut().request_clock_player_crow(1);
    step(&mut scenario, &mut input.borrow_mut());
    step(&mut scenario, &mut input.borrow_mut());
    let held = scenario.state.player_crow_state().expect("player crow");
    assert_eq!(held.player, 1);
    assert_eq!(held.move_x_milli, 0);
    assert_eq!(held.flap_y_milli, 0);
    assert_eq!(held.flaps, 0);
    assert_eq!(held.pecks, 0);

    // Release to neutral, then apply continuous analog X/Y + flap + peck.
    gamepads
        .borrow_mut()
        .set_seat(0, pad(0.0, 0.0, false, false));
    step(&mut scenario, &mut input.borrow_mut());
    gamepads
        .borrow_mut()
        .set_seat(0, pad(0.55, -0.7, true, false));
    step(&mut scenario, &mut input.borrow_mut());
    let jumped = scenario.state.player_crow_state().unwrap();
    assert!(
        jumped.move_x_milli > 100 && jumped.move_x_milli < 900,
        "continuous analog X should preserve partial stick: {}",
        jumped.move_x_milli
    );
    assert!(
        jumped.flap_y_milli < -100 && jumped.flap_y_milli > -950,
        "continuous analog Y should preserve partial stick: {}",
        jumped.flap_y_milli
    );
    assert_eq!(jumped.jumps, 1, "first grounded press jumps like the duck");
    assert_eq!(jumped.flaps, 0);

    // Releasing the jump and pressing again midair enters flap time, then X
    // triggers a midair peck.
    gamepads.borrow_mut().disconnect_seat(0);
    step(&mut scenario, &mut input.borrow_mut());
    input.borrow_mut().press(GameKey::NesUp);
    input.borrow_mut().press(GameKey::P1Laser);
    step(&mut scenario, &mut input.borrow_mut());
    input.borrow_mut().release(GameKey::P1Laser);
    input.borrow_mut().release(GameKey::NesUp);
    for _ in 0..4 {
        step(&mut scenario, &mut input.borrow_mut());
    }
    input.borrow_mut().press(GameKey::ClockCrowPeck);
    step(&mut scenario, &mut input.borrow_mut());
    let air_peck = scenario.state.player_crow_state().unwrap();
    assert_eq!(air_peck.jumps, 1);
    assert_eq!(air_peck.flaps, 1);
    assert_eq!(air_peck.pecks, 1);
    assert!(air_peck.midair_peck);
}
