use super::*;
use crate::thruster_visual_tests::{raster, svg, write_png};
use engine_common::{ClockArenaOwner, ClockArenaRemap, ClockArenaUnavailable, ClockEventProfile};
use engine_core::Vec2;
use scenario_clock::{
    EVENT_CATALOG,
    arena_fixture::{FixtureBall, FixtureStart},
};

/// A run at `viewport` that starts with `fixture`, after four seconds.
fn settled(viewport: Viewport, fixture: FixtureStart) -> ClockClientScenario {
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: viewport.aspect_ratio(),
            event_profile: ClockEventProfile::Off,
            arena_fixture: fixture,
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
    for _ in 0..240 {
        ClockScenario::step(&mut state, &[], Duration::from_millis(16));
    }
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

/// Both render adapters draw each of the fixtures' balls where it rests, at
/// its size.
#[test]
fn both_adapters_draw_the_fixture_where_it_rests() {
    let output = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("picade", Viewport::new(1024.0, 768.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ] {
        let (fixture, plain) = (
            settled(viewport, FixtureStart::TwoOwners),
            settled(viewport, FixtureStart::None),
        );
        let scale = viewport.height / scenario_clock::room_height(viewport.aspect_ratio());
        // Each ball's center in pixels, and its radius.
        let balls: Vec<_> = fixture
            .state
            .arena_fixtures()
            .into_iter()
            .flat_map(|owner| {
                owner.balls.into_iter().map(move |ball| {
                    (
                        viewport.width * 0.5 + ball.position.x * scale,
                        viewport.height * 0.5 - ball.position.y * scale,
                        owner.radius * scale,
                    )
                })
            })
            .collect();
        assert_eq!(balls.len(), 5);
        let frames = fixture.render_frames(viewport);
        // The fixture draws the balls as filled circles in a color the plain run does not have.
        let circle_fills = |scenario: &ClockClientScenario| -> Vec<engine_common::RenderColor> {
            scenario
                .render_frames(viewport)
                .into_iter()
                .flat_map(|frame| frame.layers)
                .flat_map(|layer| layer.primitives)
                .filter_map(|primitive| match primitive {
                    engine_common::RenderPrimitive::Circle(circle) => {
                        circle.fill.map(|fill| fill.color)
                    }
                    _ => None,
                })
                .collect()
        };
        let plain_colors = circle_fills(&plain);
        let added: Vec<_> = circle_fills(&fixture)
            .into_iter()
            .filter(|color| !plain_colors.contains(color))
            .collect();
        assert_eq!(added.len(), balls.len(), "{viewport:?}");
        assert!(added.iter().all(|color| *color == added[0]), "{viewport:?}");
        // The raster adapter paints every pixel whose center lies within a
        // ball. It rounds each row of a disc outward to whole pixels, which can
        // paint a pixel centered up to about a pixel and a half beyond a ball,
        // never two.
        let (pixels, background) = (
            raster(&frames[0], viewport),
            raster(&plain.render_frames(viewport)[0], viewport),
        );
        let width = pixels.width() as usize;
        let mut discs = vec![(0, 0); balls.len()];
        for (index, (now, before)) in pixels
            .as_slice()
            .iter()
            .zip(background.as_slice())
            .enumerate()
        {
            let (x, y) = ((index % width) as f32 + 0.5, (index / width) as f32 + 0.5);
            let (nearest, reach) = balls
                .iter()
                .map(|&(cx, cy, radius)| (x - cx).hypot(y - cy) - radius)
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            assert!(
                now == before || reach <= 2.0,
                "{viewport:?}: ({x}, {y}) changed {reach} beyond ball {nearest}"
            );
            if reach <= 0.0 {
                discs[nearest].0 += usize::from(now != before);
                discs[nearest].1 += 1;
            }
        }
        for (ball, (changed, inside)) in balls.iter().zip(discs) {
            assert!(
                inside > 0 && changed == inside,
                "{viewport:?} {ball:?}: {changed} of {inside}"
            );
        }
        if let Some(output) = &output {
            write_png(&output.join(format!("arena-fixture-{name}.png")), &pixels);
            std::fs::write(
                output.join(format!("arena-fixture-{name}.svg")),
                svg(&frames[0], viewport),
            )
            .unwrap();
        }
    }
}

/// A run at `viewport` two seconds after a fixture of two balls dropped at
/// `x`, in meters.
fn crowded(viewport: Viewport, x: [f32; 2]) -> ClockClientScenario {
    let mut state = ClockScenario::init(
        ClockConfig {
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
    let height = state.default_arena_fixture()[0].position.y;
    let balls = x.map(|x| FixtureBall {
        position: Vec2::new(x, height),
        velocity: Vec2::ZERO,
    });
    assert_eq!(state.admit_arena_fixture(&balls), Ok(0));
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
    for _ in 0..120 {
        ClockScenario::step(&mut scenario.state, &[], Duration::from_millis(16));
    }
    scenario
}

/// Clock's state names the arena's residents, and gives each event the arena
/// would refuse its reason, as a resize the residents do not fit leaves them.
#[test]
fn clock_state_publishes_the_arena_and_why_it_refuses_an_event() {
    // Two balls near the right edge of the HyperPixel's room, 68 m out.
    let scenario = crowded(Viewport::new(800.0, 480.0), [51.0, 56.0]);
    let clock = scenario.clock_state().unwrap();
    let arena = clock.arena.as_ref().expect("the arena");
    assert_eq!(arena.claims.len(), 1);
    assert_eq!(arena.claims[0].owner, ClockArenaOwner::Fixture { index: 0 });
    assert_eq!(arena.claims[0].population.bodies, 2);
    assert!(arena.last_step.is_some());
    // The fixture occupies the ground for the hills and the flock's exit.
    for event in &clock.events {
        let occupied = matches!(
            event.kind,
            engine_common::ClockEventKind::Tanks | engine_common::ClockEventKind::CountingSheep
        );
        assert_eq!(
            event.blocked_by_arena,
            occupied.then_some(ClockArenaUnavailable::Placement),
            "{:?}",
            event.kind
        );
    }

    // The 4:1 strip's room is 242 m wide, and every view from 5:9 to 9:4 is
    // 136 m wide, so a resize narrows the room only from the strip. Two balls
    // beyond a square view's right edge, which it could only take by bringing
    // them into each other.
    let mut scenario = crowded(Viewport::new(1920.0, 480.0), [84.0, 92.0]);
    scenario.set_viewport(Viewport::new(480.0, 480.0));
    let clock = scenario.clock_state().unwrap();
    let arena = clock.arena.as_ref().expect("the arena");
    assert!(arena.accounting.layout_incompatible);
    assert_eq!(arena.accounting.last_remap, Some(ClockArenaRemap::Declined));
    // The spider, the crow and the birds at the chess board, no residents,
    // rest on the arena's floor and are refused while the residents do not
    // fit.
    for event in &clock.events {
        let refused = EVENT_CATALOG[event.kind as usize].uses_floor()
            || matches!(
                event.kind,
                engine_common::ClockEventKind::Spider
                    | engine_common::ClockEventKind::Crow
                    | engine_common::ClockEventKind::Chess
            );
        assert_eq!(
            event.blocked_by_arena,
            refused.then_some(ClockArenaUnavailable::LayoutIncompatible),
            "{:?}",
            event.kind
        );
    }
    assert_eq!(
        spacewars_control::ClockState::from_json(&clock.to_json().unwrap()).unwrap(),
        clock
    );
}

#[test]
fn both_adapters_draw_the_evergreen_at_grade_and_hide_buried_roots() {
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800., 480.)),
        ("picade", Viewport::new(1024., 768.)),
        ("portrait", Viewport::new(480., 800.)),
        ("wide", Viewport::new(1280., 720.)),
    ] {
        let run = settled(viewport, FixtureStart::Evergreen);
        let plain = settled(viewport, FixtureStart::None);
        let frames = run.render_frames(viewport);
        let background = plain.render_frames(viewport);
        let tree = run.state.evergreen().unwrap();
        let shoots = tree
            .biology
            .tissues
            .iter()
            .filter(|t| t.role == engine_core::plants::Role::Shoot)
            .count();
        assert!(
            crate::raster::primitive_count(&frames)
                >= crate::raster::primitive_count(&background) + tree.wood.len() + shoots + 1
        );
        let pixels = raster(&frames[0], viewport);
        let bare = raster(&background[0], viewport);
        let scale = viewport.height / scenario_clock::room_height(viewport.aspect_ratio());
        // A cross section of the bank through the roots looks like the
        // undisturbed floor in the ordinary view.
        let at = tree.plate.motion.position;
        let row = (viewport.height * 0.5 - (at.y - 3.) * scale) as usize;
        let x = (viewport.width * 0.5 + at.x * scale) as usize;
        let i = row * pixels.width() as usize + x;
        let r = (2. * scale) as usize;
        assert_eq!(
            pixels.as_slice()[i - r..=i + r],
            bare.as_slice()[i - r..=i + r],
            "{name}"
        );
        for part in [&tree.ball, tree.wood.last().unwrap()] {
            let center = part.motion.position;
            let x = viewport.width * 0.5 + center.x * scale;
            let y = viewport.height * 0.5 - center.y * scale;
            assert!(
                pixels
                    .as_slice()
                    .iter()
                    .zip(bare.as_slice())
                    .enumerate()
                    .any(|(i, (a, b))| {
                        let dx = (i % pixels.width() as usize) as f32 - x;
                        let dy = (i / pixels.width() as usize) as f32 - y;
                        dx.hypot(dy) < scale && a != b
                    }),
                "{name} part at {center:?}"
            );
        }
        if let Some(dir) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            write_png(&dir.join(format!("evergreen-{name}.png")), &pixels);
            std::fs::write(
                dir.join(format!("evergreen-{name}.svg")),
                svg(&frames[0], viewport),
            )
            .unwrap();
        }
    }
}

#[test]
fn both_adapters_draw_snow_from_first_flakes_through_recovery() {
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800., 480.)),
        ("picade", Viewport::new(1024., 768.)),
        ("portrait", Viewport::new(480., 800.)),
        ("wide", Viewport::new(1280., 720.)),
    ] {
        let mut run = settled(viewport, FixtureStart::Evergreen);
        ClockScenario::step(
            &mut run.state,
            &[ClockAction::trigger_event(
                engine_common::ClockEventKind::Snow,
            )],
            Duration::ZERO,
        );
        let mut tick = 0;
        for (target, phase) in [
            (600, "snowing"),
            (1079, "settled"),
            (1470, "melting"),
            (1840, "draining"),
            (2400, "clear"),
        ] {
            while tick < target {
                ClockScenario::step(&mut run.state, &[], Duration::from_nanos(16_666_667));
                tick += 1;
            }
            let frames = run.render_frames(viewport);
            let vector = run.render_frames(viewport);
            assert_eq!(frames, vector);
            let pixels = raster(&frames[0], viewport);
            let paths = svg(&vector[0], viewport);
            let state = run.clock_state().unwrap();
            let snow = state.snow.unwrap();
            assert_eq!(snow.ticks, tick);
            assert_eq!(snow.finished, target == 2400);
            assert!(state.arena.unwrap().evergreen.is_some());
            assert!(paths.len() > 1000);
            if let Some(dir) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&dir).unwrap();
                write_png(&dir.join(format!("snow-{name}-{phase}.png")), &pixels);
                std::fs::write(dir.join(format!("snow-{name}-{phase}.svg")), paths).unwrap();
            }
        }
    }
}

#[test]
fn both_adapters_draw_the_evergreen_growing_and_staying() {
    for (name, viewport) in [
        ("hyperpixel", Viewport::new(800., 480.)),
        ("picade", Viewport::new(1024., 768.)),
        ("portrait", Viewport::new(480., 800.)),
        ("wide", Viewport::new(1280., 720.)),
    ] {
        let mut run = settled(viewport, FixtureStart::None);
        ClockScenario::step(
            &mut run.state,
            &[ClockAction::trigger_event(
                engine_common::ClockEventKind::Evergreen,
            )],
            Duration::ZERO,
        );
        let mut tick = 0;
        for target in [60, 300, 600, 1679, 3000] {
            while tick < target {
                ClockScenario::step(&mut run.state, &[], Duration::from_nanos(16_666_667));
                tick += 1;
            }
            let frames = run.render_frames(viewport);
            assert_eq!(frames, run.render_frames(viewport));
            let trees = run.state.evergreens();
            let count = match (target, name) {
                (60, _) => 1,
                (_, "wide") => 2,
                _ => 3,
            };
            assert_eq!(trees.len(), count, "{name} {tick}");
            for tree in trees {
                assert!(
                    tree.wood.iter().any(|part| part.alive && part.attached),
                    "{name} {tick}"
                );
            }
            if let Some(dir) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&dir).unwrap();
                write_png(
                    &dir.join(format!("grow-{name}-{tick}.png")),
                    &raster(&frames[0], viewport),
                );
            }
        }
    }
}

#[test]
fn both_adapters_draw_a_crow_resting_on_the_snowy_tree() {
    use engine_common::{ClockCrowPhase, ClockEventKind, ClockThemeChoice};
    let viewport = Viewport::new(1024., 768.);
    let mut run = ClockClientScenario {
        state: ClockScenario::init(
            ClockConfig {
                aspect_ratio: viewport.aspect_ratio(),
                event_profile: ClockEventProfile::Off,
                theme: ClockThemeChoice::Christmas,
                ..Default::default()
            },
            // Seed whose initial digit perch stays clear of falling flakes so
            // the crow takes its treetop excursion before the visit deadline.
            44,
        ),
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
    ClockScenario::step(
        &mut run.state,
        &[ClockAction::set_reading(
            ClockReading::new(18, 34, 0).unwrap(),
        )],
        Duration::ZERO,
    );
    ClockScenario::step(
        &mut run.state,
        &[ClockAction::trigger_event(ClockEventKind::Evergreen)],
        Duration::ZERO,
    );
    let frame = Duration::from_nanos(16_666_667);
    for _ in 0..900 {
        ClockScenario::step(&mut run.state, &[], frame);
    }
    ClockScenario::step(
        &mut run.state,
        &[ClockAction::preview_event(ClockEventKind::Crow)],
        Duration::ZERO,
    );
    for _ in 0..1200 {
        ClockScenario::step(&mut run.state, &[], frame);
        let crow = run.state.crow_state().unwrap();
        if crow.phase == ClockCrowPhase::Perched
            && crow.treetop_body.is_some()
            && crow.phase_tick == 70
        {
            let (frames, pixels) = super::capture::render(&run, viewport);
            assert_eq!(frames, run.render_frames(viewport));
            assert!(
                run.state
                    .evergreens()
                    .iter()
                    .any(|tree| tree.wood.iter().any(|b| b.alive
                        && b.attached
                        && Some(b.body.entity.value()) == crow.treetop_body))
            );
            super::capture::save(&pixels, "crow-treetop.png");
            return;
        }
    }
    panic!("crow never settled on the tree during the snowfall");
}
