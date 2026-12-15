use super::*;
use engine_common::{ClockEventKind, ClockEventProfile, ClockFloorMode};

/// Previews `event` at the host's time.
fn preview(scenario: &mut ClockClientScenario, event: ClockEventKind) {
    let mut actions = scenario.actions_for_now();
    actions.push(ClockAction::preview_event(event));
    ClockScenario::step(&mut scenario.state, &actions, Duration::ZERO);
}

#[test]
fn managed_floor_is_visible_in_renderer_inputs_and_reported_in_clock_state() {
    for viewport in [
        Viewport::new(800.0, 480.0),
        Viewport::new(1024.0, 768.0),
        Viewport::new(480.0, 800.0),
    ] {
        let config = ClockConfig {
            aspect_ratio: viewport.aspect_ratio(),
            event_profile: ClockEventProfile::Off,
            ..ClockConfig::default()
        };
        let mut state = ClockScenario::init(config, 0);
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(12, 34, 56).unwrap(),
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
        };
        let mut renderer = crate::raster::RasterRenderer::new();
        for (event, mode) in [
            (None, ClockFloorMode::Closed),
            (Some(ClockEventKind::Rain), ClockFloorMode::EventOwned),
            (Some(ClockEventKind::ColorCycle), ClockFloorMode::Closed),
            (Some(ClockEventKind::Falling), ClockFloorMode::DrainOpen),
            (Some(ClockEventKind::Marquee), ClockFloorMode::Closed),
            (Some(ClockEventKind::Meltdown), ClockFloorMode::EventOwned),
        ] {
            if let Some(event) = event {
                preview(&mut scenario, event);
            }
            assert_eq!(scenario.clock_state().unwrap().floor, mode);
            let frames = scenario.render_frames(RenderBackend::Raster, viewport);
            assert_eq!(
                frames,
                scenario.render_frames(RenderBackend::Vector, viewport)
            );
            let presentation = crate::render::scene_presentation_from_frames_with_layout(
                &frames,
                viewport,
                scenario.frame_layout(),
            );
            assert!(!presentation.main_primitives.is_empty());
            let pixels = renderer
                .image_from_frames_with_layout(
                    &frames,
                    viewport,
                    scenario.frame_layout(),
                    crate::raster::RasterOptions::default(),
                )
                .to_rgb8()
                .unwrap();
            // At event tick zero there is no material in the lower floor strip.
            // Rain and Meltdown start flat/closed until water arrives.
            let row = pixels.height() as usize * 96 / 100;
            let width = pixels.width() as usize;
            let bank = pixels.as_slice()[row * width + width / 10];
            let center = pixels.as_slice()[row * width + width / 2];
            assert_eq!(
                center == bank,
                mode == ClockFloorMode::Closed
                    || matches!(event, Some(ClockEventKind::Rain | ClockEventKind::Meltdown)),
                "{event:?}, {viewport:?}"
            );
            if event == Some(ClockEventKind::Rain) {
                assert_eq!(
                    scenario
                        .clock_state()
                        .unwrap()
                        .rain
                        .unwrap()
                        .floor_open_milli,
                    0
                );
            }
        }
        preview(&mut scenario, ClockEventKind::Duck);
        assert_eq!(
            scenario.clock_state().unwrap().floor,
            ClockFloorMode::EventOwned
        );
    }
}
