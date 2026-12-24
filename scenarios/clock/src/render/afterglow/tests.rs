use super::*;
use crate::{ClockAction, ClockConfig};
use engine_common::{ClockEventKind, ClockEventProfile, ClockFont, ClockFontSettings, Scenario};
use std::time::Duration;

fn start(kind: ClockEventKind, font: ClockFont) -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            fonts: ClockFontSettings {
                selected: font,
                ..Default::default()
            },
            time_format: ClockTimeFormat::TwelveHour,
            ..ClockConfig::default()
        },
        42,
    );
    ClockScenario::step(
        &mut state,
        &[
            ClockAction::set_reading(ClockReading::new(12, 59, 58).unwrap()),
            ClockAction::preview_event(kind),
        ],
        Duration::ZERO,
    );
    assert_eq!(state.event_kind(), Some(kind));
    state
}

fn advance(state: &mut ClockState, ticks: u64) {
    for _ in 0..ticks {
        ClockScenario::step(state, &[], Duration::from_secs_f64(1.0 / 60.0));
    }
}

fn trace(state: &ClockState) -> Vec<RenderPrimitive> {
    let mut frame = RenderFrame::default();
    render(&mut frame, state, Layout::new(state.aspect_ratio()));
    frame
        .layers
        .into_iter()
        .flat_map(|l| l.primitives)
        .collect()
}

#[test]
fn random_is_repeatable_with_three_equal_shares_and_one_rare_style() {
    let mut counts = [0; ClockAfterglow::ALL.len()];
    for seed in 0..60_000 {
        let style = random_afterglow(seed);
        assert_eq!(random_afterglow(seed), style);
        counts[style as usize] += 1;
    }
    for style in ClockAfterglow::ALL {
        let count = counts[style as usize];
        eprintln!("{style:?} drew {count} of 60000 seeds");
        match style {
            ClockAfterglow::Pinpoints | ClockAfterglow::Embers | ClockAfterglow::GhostDigits => {
                assert!((18_300..=19_700).contains(&count), "{style:?} {count}");
            }
            ClockAfterglow::Constellations => assert!((2_700..=3_300).contains(&count)),
            ClockAfterglow::Off | ClockAfterglow::Random => assert_eq!(count, 0),
        }
    }
}

#[test]
fn random_keeps_its_draw_through_visitors_and_manual_overrides() {
    let mut state = start(ClockEventKind::Falling, ClockFont::Classic);
    advance(&mut state, 120);
    let settings = state.settings();
    assert_eq!(settings.afterglow, ClockAfterglow::Random);
    let original = trace(&state);
    assert!(!original.is_empty());
    let event = state.event_id();
    ClockScenario::step(
        &mut state,
        &[ClockAction::preview_event(ClockEventKind::Crow)],
        Duration::ZERO,
    );
    assert_eq!(state.event_id(), event + 1);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Falling));
    assert_eq!(trace(&state), original);
    for style in [
        ClockAfterglow::Off,
        ClockAfterglow::Constellations,
        ClockAfterglow::Random,
    ] {
        let change = ClockAction::configure(ClockSettings {
            afterglow: style,
            ..settings
        });
        ClockScenario::step(&mut state, &[change], Duration::ZERO);
        assert_eq!(trace(&state).is_empty(), style == ClockAfterglow::Off);
    }
    assert_eq!(trace(&state), original);
}

#[test]
fn a_new_event_draws_again_even_if_it_is_the_same_kind() {
    let mut state = start(ClockEventKind::Falling, ClockFont::Classic);
    let mut seen = [false; ClockAfterglow::ALL.len()];
    for _ in 0..24 {
        let seed = state.schedule.next_seed(ClockEventKind::Falling);
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Falling)],
            Duration::ZERO,
        );
        assert_eq!(state.random_afterglow, random_afterglow(seed));
        seen[state.random_afterglow as usize] = true;
    }
    assert!(seen.into_iter().filter(|s| *s).count() >= 3);
}

#[test]
fn only_the_missing_face_leaves_light_and_it_fades_as_the_pieces_return() {
    use ClockEventKind::*;
    for kind in [Falling, Explosion, Coins, Meltdown] {
        let mut state = start(kind, ClockFont::Classic);
        assert!(trace(&state).is_empty());
        let total = state.event_duration_ticks(kind);
        advance(&mut state, total / 2);
        assert_eq!(
            strength(state.active_event.as_ref().unwrap()),
            1.0,
            "{kind:?}"
        );
        advance(&mut state, total - total / 2 - 12);
        let faint = strength(state.active_event.as_ref().unwrap());
        assert!(faint > 0.0 && faint < 0.1, "{kind:?}: {faint}");
        advance(&mut state, 12);
        assert!(trace(&state).is_empty(), "{kind:?}");
    }
    let mut state = start(ColorCycle, ClockFont::Classic);
    advance(&mut state, 100);
    assert!(trace(&state).is_empty());
}

#[test]
fn light_spells_the_latest_time_in_the_active_font_even_before_the_pieces_return() {
    for font in ClockFont::ALL {
        let mut state = start(ClockEventKind::Falling, font);
        advance(&mut state, 100);
        let layout = Layout::new(state.aspect_ratio());
        let pieces = state.segments().to_vec();
        let settings = ClockSettings {
            afterglow: ClockAfterglow::Pinpoints,
            ..state.settings()
        };
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::configure(settings),
                ClockAction::set_reading(ClockReading::new(13, 0, 0).unwrap()),
            ],
            Duration::ZERO,
        );
        assert_eq!(state.segments(), pieces);
        // 1:00 PM, including the empty leading slot and both colon dots.
        let mut expected = Vec::new();
        for (slot, digit) in [(1, 1), (2, 0), (3, 0)] {
            for cell in fonts::glyph(font, Some(digit)).cells() {
                let p = layout.slot_cell_center(slot, cell);
                expected.push(RenderPoint::new(p.x, p.y));
            }
        }
        expected.extend(colon_centers(layout).map(|p| RenderPoint::new(p.x, p.y)));
        let marks = trace(&state);
        let dots = marks
            .iter()
            .filter_map(|p| match p {
                RenderPrimitive::Circle(c) => Some(c.center),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(dots, expected, "{font:?}");
        let label = Glyph::for_label("PM")
            .iter()
            .map(|g| g.cells().count())
            .sum::<usize>();
        assert_eq!(marks.len(), expected.len() + label);
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_time_unknown()],
            Duration::ZERO,
        );
        assert_eq!(
            trace(&state).len(),
            4 * fonts::glyph(font, Some(digits::DASH)).cells().count() + 2
        );
    }
}

#[test]
fn pieces_cross_the_lit_colon_without_a_style_change_reordering_the_shade() {
    let mut state = start(ClockEventKind::Falling, ClockFont::Classic);
    advance(&mut state, 150);
    assert!(state.display().colon_lit);
    let shade = plant_face_polygons(&state);
    for style in ClockAfterglow::ALL {
        let settings = ClockSettings {
            afterglow: style,
            ..state.settings()
        };
        ClockScenario::step(
            &mut state,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );
        assert_eq!(plant_face_polygons(&state), shade);
        assert_eq!(
            filled_polygons(render_frame(&state), ACTIVE_CELL_LAYER),
            shade
        );
    }
}

#[test]
fn switching_styles_on_pause_only_changes_the_light() {
    let mut state = start(ClockEventKind::Falling, ClockFont::Classic);
    advance(&mut state, 150);
    assert!(colon_palette(&state).fill.g < state.palette().fill.g * 0.2);
    // Compare the whole scene on a dark beat so even the colon under
    // the two light marks has the same color with Afterglow off.
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(12, 59, 59).unwrap(),
        )],
        Duration::ZERO,
    );
    let surfaces = state.digit_surfaces();
    let occluders = plant_face_polygons(&state);
    let mut original = None;
    for style in ClockAfterglow::ALL {
        let settings = ClockSettings {
            afterglow: style,
            ..state.settings()
        };
        ClockScenario::step(
            &mut state,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );
        if style == ClockAfterglow::Off {
            assert_eq!(colon_palette(&state), state.palette());
        }
        assert_eq!(state.simulation_tick(), 150);
        assert_eq!(state.digit_surfaces(), surfaces);
        assert_eq!(plant_face_polygons(&state), occluders);
        let mut frame = render_frame(&state);
        assert_eq!(frame, render_frame(&state));
        assert_eq!(
            frame.layers.iter().any(|l| l.z == LAYER),
            style != ClockAfterglow::Off
        );
        frame.layers.retain(|l| l.z != LAYER);
        assert_eq!(&frame, original.get_or_insert_with(|| frame.clone()));
    }
}
