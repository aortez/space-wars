//! The birds among what stays in the scene: the balls a run can start with,
//! soil, grass and moss, a ball that rolls in while they play or comes to
//! rest in the duck's way out, and the floor opening under them. The stage
//! keeps clear of all of it, or the birds stay away. The arena takes one
//! rigid step a tick throughout, and every owner keeps within its claim.
//! Nothing of the visit stays behind to hold anything up or keep it still,
//! and the scenery it found is as a run without the visit has it.

use super::*;
use crate::arena_fixture::{ArenaFixture, FixtureBall, FixtureStart};

/// The views the board is qualified at.
const VIEWS: [f32; 3] = [800.0 / 480.0, 1024.0 / 768.0, 480.0 / 800.0];

/// The arena's own closed floor. It is kept under the birds, and under the
/// residents only while one of them rests on it: soil and plants need none.
const FLOOR: PhysicsId = PhysicsId::new(arena::ids::canonical::ARENA_FLOOR.start);

/// A Clock in the view `aspect_ratio` lays out, which starts its run with
/// `fixture`'s balls and has let them come to rest.
fn with_fixture(seed: u64, aspect_ratio: f32, fixture: FixtureStart) -> ClockState {
    let config = ClockConfig {
        event_profile: ClockEventProfile::Off,
        aspect_ratio,
        arena_fixture: fixture,
        ..ClockConfig::default()
    };
    let mut state = ClockScenario::init(config, seed);
    let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
    ClockScenario::step(&mut state, &[reading], Duration::ZERO);
    ticks(&mut state, 300);
    state
}

/// Where each fixture ball is, and how fast it goes.
fn balls(state: &ClockState) -> Vec<(Vec2, Vec2)> {
    state
        .arena_fixtures()
        .iter()
        .flat_map(|fixture| fixture.balls.iter())
        .map(|ball| (ball.position, ball.velocity))
        .collect()
}

/// A Clock with soil across its floor and moss in the middle of it, grown
/// for ten seconds.
fn mossy(seed: u64) -> ClockState {
    let mut state = clock(seed);
    state.admit_soil();
    let soil = state.soil.as_ref().unwrap();
    let middle = soil.column_at(0.0);
    for column in middle - 3..middle + 3 {
        state.plants.plant_moss(soil, column).expect("a mat");
    }
    ticks(&mut state, 600);
    state
}

/// Ticks `state` and `reference` together until the visit at `state`'s
/// board has gone, which packs up once it has taken its first action. The
/// arena steps once a tick in both, and while the visit is there it holds
/// the visit's board and birds and the floor under them beside what
/// `reference` holds.
fn beside(state: &mut ClockState, reference: &mut ClockState) {
    let mut ticked = 0;
    while let Some(visit) = state.chess_visit() {
        if actions_of(state) == 1 && !visit.packing() {
            assert!(state.pack_chess_visit(Ending::Next));
        }
        ticks(state, 1);
        ticks(reference, 1);
        ticked += 1;
        let (now, without) = (state.arena_accounting(), reference.arena_accounting());
        assert_eq!(now.steps, without.steps, "tick {ticked}");
        let mut with_own = entities(reference);
        with_own.extend(own(state));
        if state.chess_visit().is_some() && !with_own.contains(&FLOOR) {
            with_own.push(FLOOR);
        }
        with_own.sort();
        assert_eq!(entities(state), with_own, "tick {ticked}");
        assert!(within_claims(state), "tick {ticked}");
        assert!(ticked < LONGEST, "the visit never left");
    }
}

/// The scenery of `state` is as `reference`'s: the arena's owners and
/// bodies, the soil, the plants and the fixtures' balls.
fn as_found(state: &ClockState, reference: &ClockState, what: &str) {
    assert_eq!(state.arena.owners(), reference.arena.owners(), "{what}");
    assert_eq!(entities(state), entities(reference), "{what}");
    let (now, without) = (state.arena_accounting(), reference.arena_accounting());
    assert_eq!(
        (now.steps, now.bodies, now.colliders),
        (without.steps, without.bodies, without.colliders),
        "{what}"
    );
    assert_eq!(
        state.soil().map(|soil| soil.quads()),
        reference.soil().map(|soil| soil.quads()),
        "{what}"
    );
    if Layout::new(state.aspect_ratio())
        .compact_chess_face()
        .is_some()
    {
        let plants = state.plant_areas();
        for tissue in reference.plant_areas() {
            assert!(
                plants.contains(&tissue),
                "{what}: missing plant tissue {tissue:?}"
            );
        }
    } else {
        assert_eq!(state.plant_areas(), reference.plant_areas(), "{what}");
    }
    assert_eq!(state.arena_fixtures(), reference.arena_fixtures(), "{what}");
}

#[test]
fn the_balls_a_run_can_start_with_leave_the_birds_no_room_and_stay_where_they_rest() {
    for aspect_ratio in VIEWS {
        for fixture in [FixtureStart::Default, FixtureStart::TwoOwners] {
            let what = format!("{fixture:?} at {aspect_ratio:.3}");
            let mut state = with_fixture(321, aspect_ratio, fixture);
            let resting = balls(&state);
            assert!(
                resting.iter().all(|(_, velocity)| *velocity == Vec2::ZERO),
                "{what}"
            );
            // One ball rests in the middle of the floor and one to each side
            // of the face, and the second owner's nearer the edges.
            turned_away(&mut state, Refusal::Stage(stage::Refusal::NoRoom));
            ticks(&mut state, 60);
            assert_eq!(balls(&state), resting, "{what}");
        }
    }
}

#[test]
fn moss_keeps_the_board_off_it_and_a_visit_leaves_the_moss_and_the_soil_as_it_found_them() {
    let (mut state, mut reference) = (mossy(322), mossy(322));
    let moss = state.plant_areas();
    assert!(!moss.is_empty());
    state.admit_chess_visit().expect("a visit");
    let stage = *state.chess_visit().unwrap().stage();
    let rooms = [stage.room(Side::Left), stage.room(Side::Right)];
    for area in [stage.board, stage.way(stage.duck)]
        .into_iter()
        .chain(rooms)
    {
        assert!(moss.iter().all(|mat| !mat.overlaps(area)), "{area:?}");
    }
    // Without the moss the board would stand in the middle.
    assert!(stage.board.min.x > 0.0 || stage.board.max.x < 0.0, "aside");
    beside(&mut state, &mut reference);
    assert_eq!(actions_of(&state), 1);
    as_found(&state, &reference, "after the visit");
    // The moss goes on growing with every pre-existing tissue preserved.
    let after_visit = state.plant_areas();
    for tick in 1..=600 {
        ticks(&mut state, 1);
        ticks(&mut reference, 1);
        let now = state.plant_areas();
        for tissue in reference.plant_areas() {
            assert!(
                now.contains(&tissue),
                "tick {tick}: missing moss tissue {tissue:?}"
            );
        }
    }
    assert!(state.plant_areas().len() >= after_visit.len());
    as_found(&state, &reference, "ten seconds on");
}

#[test]
fn a_ball_that_rolls_in_while_the_birds_play_has_them_pack_up_and_rolls_on_over_the_floor() {
    let mut state = clock(323);
    state.admit_chess_visit().expect("a visit");
    while state.chess_visit().unwrap().phase() != Phase::Playing {
        ticks(&mut state, 1);
    }
    let stage = *state.chess_visit().unwrap().stage();
    let layout = Layout::new(state.aspect_ratio());
    // From the crow's side toward the board, at a cell and a half a second:
    // the board's side lifts a ball that rolls into it, and one twice as
    // fast is lifted more than a tenth of its radius off the floor. A ball
    // that comes to rest in the duck's way is the next test's.
    let cells = (layout.bounds_max.x - layout.bounds_min.x) / layout.pitch;
    let (ball, away) = match stage.duck {
        Side::Left => (state.rolling_arena_ball(cells - 2.0, -1.5), 1.0),
        Side::Right => (state.rolling_arena_ball(2.0, 1.5), -1.0),
    };
    state.admit_arena_fixture(&[ball]).expect("the ball");
    // The fixture's one ball, on the floor as it is drawn: nothing of the
    // visit holds it up.
    let on_the_floor = |state: &ClockState, what: &str| {
        let fixtures = state.arena_fixtures();
        let [fixture] = &fixtures[..] else {
            panic!("one fixture, {what}");
        };
        let [ball] = fixture.balls[..] else {
            panic!("one ball, {what}");
        };
        assert_eq!(
            (fixture.index, ball.slot, fixture.fallen),
            (0, 0, 0),
            "{what}"
        );
        let floor = layout.floor_y + fixture.radius;
        let off = (ball.position.y - floor).abs();
        assert!(off < fixture.radius * 0.1, "{ball:?}, {what}");
        ball
    };
    let (mut steps, mut ticked, mut packed) = (state.arena_accounting().steps, 0, None);
    while let Some(visit) = state.chess_visit() {
        if visit.packing() {
            packed.get_or_insert(actions_of(&state));
        }
        ticks(&mut state, 1);
        ticked += 1;
        steps += 1;
        assert_eq!(state.arena_accounting().steps, steps, "tick {ticked}");
        assert!(within_claims(&state), "tick {ticked}");
        on_the_floor(&state, &format!("tick {ticked}"));
        assert!(ticked < LONGEST, "the visit never left");
    }
    // The birds packed up for it, and played nothing more.
    let departure = state.chess_run_state().last_departure.unwrap();
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Taken, None)
    );
    assert_eq!(Some(actions_of(&state)), packed);
    // Nothing of the visit is left, and the ball remains cleanly on the floor
    // on the crow's side (never trapped or carried off by the board or birds).
    assert_eq!(own(&state), []);
    assert_eq!(state.arena.owners(), [arena::Owner::Fixture(0)]);
    let ball = on_the_floor(&state, "as the visit left");
    assert!(
        (ball.position.x - stage.board.center().x) * away > 0.0,
        "{ball:?}"
    );
    assert!(ball.velocity.x * away >= -1e-3, "{ball:?}");
    ticks(&mut state, 60);
    let later = on_the_floor(&state, "a second on");
    assert!(
        (later.position.x - ball.position.x) * away >= -1e-3,
        "{later:?}"
    );
}

#[test]
fn a_ball_at_rest_in_the_ducks_way_out_ends_the_visit_where_it_stands_and_stays_there() {
    let (mut state, mut reference) = (furnished(325), furnished(325));
    state.admit_chess_visit().expect("a visit");
    while state.chess_visit().unwrap().phase() != Phase::Playing {
        ticks(&mut state, 1);
        ticks(&mut reference, 1);
    }
    // A ball that has rolled in while the birds play and come to rest in
    // the duck's way, where the visit does not look until the duck goes for
    // the case. The same ball comes to rest in the same Clock without the
    // visit.
    let stage = *state.chess_visit().unwrap().stage();
    let layout = Layout::new(state.aspect_ratio());
    let radius = ArenaFixture::radius(layout);
    let at = Vec2::new(stage.way(stage.duck).center().x, layout.floor_y + radius);
    let ball = FixtureBall {
        position: at,
        velocity: Vec2::ZERO,
    };
    let index = state.admit_arena_fixture(&[ball]).expect("the ball");
    assert_eq!(reference.admit_arena_fixture(&[ball]), Ok(index));
    assert!(state.pack_chess_visit(Ending::Next));
    let actions = actions_of(&state);
    let mut lifted = false;
    let mut ticked = 0;
    while let Some(visit) = state.chess_visit() {
        lifted |= matches!(
            visit.duck().task(),
            Task::Lifting | Task::Turning | Task::Taking
        );
        ticks(&mut state, 1);
        ticks(&mut reference, 1);
        ticked += 1;
        let (now, without) = (state.arena_accounting(), reference.arena_accounting());
        assert_eq!(now.steps, without.steps, "tick {ticked}");
        assert!(within_claims(&state), "tick {ticked}");
        assert_eq!(balls(&state), balls(&reference), "tick {ticked}");
        assert!(ticked < LONGEST, "the visit never left");
    }
    // It ended where it stood as the duck went for the case, which it
    // never lifted.
    assert!(!lifted);
    let departure = state.chess_run_state().last_departure.unwrap();
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, Some(Ending::Taken))
    );
    assert_eq!(actions_of(&state), actions);
    as_found(&state, &reference, "as the visit ended");
    let fixtures = state.arena_fixtures();
    let fixture = fixtures.iter().find(|fixture| fixture.index == index);
    let [rest] = fixture.expect("the ball's fixture").balls[..] else {
        panic!("the one ball");
    };
    assert!(rest.position.distance_to(at) < radius * 0.1, "{rest:?}");
    assert_eq!(rest.velocity, Vec2::ZERO);
}

#[test]
fn the_drain_opening_under_the_birds_ends_the_visit_where_it_stands_and_leaves_the_scenery_be() {
    let (mut state, mut reference) = (furnished(324), furnished(324));
    state.admit_chess_visit().expect("a visit");
    let board = state.chess_visit().unwrap().stage().board;
    while state.chess_visit().unwrap().phase() != Phase::Playing {
        ticks(&mut state, 1);
        ticks(&mut reference, 1);
    }
    // Nothing of the Clock's opens the drain while the birds are there, but
    // the visit does not count on that.
    let lip = Layout::new(state.aspect_ratio()).drain_half_width();
    assert!(
        board.min.x < lip && board.max.x > -lip,
        "{board:?} over the drain"
    );
    for clock in [&mut state, &mut reference] {
        clock.floor.acquire(ClockEventKind::Falling);
    }
    ticks(&mut state, 1);
    ticks(&mut reference, 1);
    assert!(state.chess_visit().is_none());
    let departure = state.chess_run_state().last_departure.unwrap();
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Floor, Some(Ending::Floor))
    );
    as_found(&state, &reference, "as the visit ended");
    for (open, ticked) in [(true, 300), (false, 300)] {
        if !open {
            for clock in [&mut state, &mut reference] {
                clock.floor.release(ClockEventKind::Falling);
            }
        }
        for tick in 1..=ticked {
            ticks(&mut state, 1);
            ticks(&mut reference, 1);
            assert_eq!(entities(&state), entities(&reference), "tick {tick}");
        }
        as_found(
            &state,
            &reference,
            if open { "open" } else { "closed again" },
        );
    }
    assert!(within_claims(&state));
}
