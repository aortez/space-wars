use std::time::Duration;

use engine_chess::{DrawClaim, DrawReason, Move, Outcome};
use engine_common::{ClockEventProfile, Scenario};

use super::*;
use crate::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario, ClockState};

/// One of the Clock's ticks.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// Ticks `play` `ticks` times, and returns each event with the tick of play
/// it came on.
fn play_for(play: &mut Play, exhibition: &mut Exhibition, ticks: u64) -> Vec<(u64, Event)> {
    (0..ticks)
        .filter_map(|_| play.tick(exhibition).map(|event| (play.ticks(), event)))
        .collect()
}

/// The game of the match in hand.
fn game(exhibition: &Exhibition) -> &Game {
    exhibition.current().expect("a match").game()
}

/// Admits a visit to `exhibition`'s match, with both birds playing it at
/// `strength`.
fn playing_at(exhibition: &mut Exhibition, strength: Strength) -> &Match {
    exhibition.admit();
    let current = exhibition.current.as_mut().expect("a match");
    current.crow = strength;
    current.duck = strength;
    current
}

/// An exhibition whose first match starts from `fen` and has had `moves`.
fn starting_from(fen: &str, moves: &[&str]) -> Exhibition {
    let mut exhibition = Exhibition::new(7);
    exhibition.admit();
    let current = exhibition.current.as_mut().expect("a match");
    current.game = Game::new(current.seed, Position::from_fen(fen).expect("a position"));
    for text in moves {
        let game = &mut current.game;
        let color = game.position().side_to_move();
        let mv = Move::parse(text).expect("a move");
        game.apply(game.revision(), color, Action::Move(mv))
            .expect("a legal move");
    }
    exhibition
}

fn resign(exhibition: &mut Exhibition) {
    let game = &mut exhibition.current.as_mut().expect("a match").game;
    let color = game.position().side_to_move();
    game.apply(game.revision(), color, Action::Resign)
        .expect("the player to move may resign");
}

impl Play {
    /// Has the bird to move take `action` at the end of the turn, whatever
    /// its search finds.
    fn intend(&mut self, game: &Game, action: Action) {
        let choice = match action {
            Action::Move(mv) => mv,
            _ => game.legal_moves()[0],
        };
        self.turn = Turn::Decided(Decision {
            revision: game.revision(),
            action,
            choice,
            score: None,
            depth: 0,
            nodes: 0,
            candidates: 1,
            seed: 0,
        });
    }
}

#[test]
fn the_bird_to_move_acts_every_three_seconds_and_knows_its_action_a_second_before() {
    let Pace { turn, reach, .. } = Pace::CLOCK;
    assert_eq!((turn, reach), (180, 60));
    let mut exhibition = Exhibition::new(1);
    let mut play = Play::begin(exhibition.admit(), Pace::CLOCK);
    let mut events = Vec::new();
    let mut reaching = Vec::new();
    for _ in 0..6 * turn {
        if let Some(event) = play.tick(&mut exhibition) {
            events.push((play.ticks(), event));
        }
        reaching.push(play.reaching().is_some());
    }

    let ticks: Vec<_> = events.iter().map(|(tick, _)| *tick).collect();
    let expected: Vec<_> = (1..=6)
        .flat_map(|count| [count * turn - reach, count * turn])
        .collect();
    assert_eq!(ticks, expected);
    let expected: Vec<_> = (1..=6 * turn)
        .map(|tick| tick % turn >= turn - reach)
        .collect();
    assert_eq!(reaching, expected);

    let mut bird = exhibition.current().expect("a match").bird(Color::White);
    let mut moves = Vec::new();
    for (turn, pair) in events.chunks(2).enumerate() {
        let [
            (
                _,
                Event::Reach {
                    bird: reacher,
                    action: reached,
                },
            ),
            (
                _,
                Event::Act {
                    bird: actor,
                    action,
                    transition,
                },
            ),
        ] = pair
        else {
            panic!("a reach and then an act: {pair:?}");
        };
        assert_eq!((*reacher, *actor), (bird, bird), "turn {turn}");
        assert_eq!(reached, action, "turn {turn}");
        assert_eq!(transition.revision.actions as usize, turn + 1);
        let Action::Move(mv) = action else {
            panic!("a move from the start: {action:?}");
        };
        moves.push(*mv);
        bird = bird.other();
    }
    assert_eq!(game(&exhibition).moves(), moves);
}

#[test]
fn the_first_match_draws_white_from_the_seed_and_each_new_match_changes_hands() {
    let firsts: Vec<_> = (0..16)
        .map(|seed| Exhibition::new(seed).admit().bird(Color::White))
        .collect();
    assert!(
        firsts.contains(&Bird::Crow) && firsts.contains(&Bird::Duck),
        "{firsts:?}"
    );

    let mut exhibition = Exhibition::new(3);
    let first = exhibition.admit().bird(Color::White);
    let mut sessions = Vec::new();
    for number in 1..=4 {
        let current = exhibition.admit();
        assert_eq!(current.number(), number);
        let white = if number % 2 == 1 {
            first
        } else {
            first.other()
        };
        assert_eq!(current.bird(Color::White), white);
        assert_eq!(current.bird(Color::Black), white.other());
        assert_eq!(current.game().position(), &Position::initial());
        sessions.push(current.game().revision().session);
        // Admitted again before it has ended, a visit plays the same match.
        assert_eq!(exhibition.admit().number(), number);

        resign(&mut exhibition);
        // An ended match stays in hand until the next admission.
        let ended = exhibition.current().expect("the ended match");
        assert_eq!(
            (ended.number(), ended.game().outcome().is_some()),
            (number, true)
        );
    }
    sessions.sort_unstable();
    sessions.dedup();
    assert_eq!(sessions.len(), 4, "each match is its own session");
}

#[test]
fn a_match_played_over_many_visits_is_the_match_played_in_one() {
    let mut whole = Exhibition::new(11);
    let mut play = Play::begin(whole.admit(), Pace::CLOCK);
    for _ in 0..40 * Pace::CLOCK.turn {
        play.tick(&mut whole);
    }
    let reference = game(&whole).clone();
    let done = |visits: &Exhibition| game(visits).revision() == reference.revision();

    // Visits that end as a turn begins, just before and just after the bird
    // reaches or acts, and after whole turns. Each round of them plays 43
    // actions, so a hundred visits are more than enough.
    let Pace { turn, reach, .. } = Pace::CLOCK;
    let reached = turn - reach;
    let lengths = [
        1,
        reached - 1,
        reached,
        reached + 1,
        turn - 1,
        turn,
        turn + 1,
        2 * turn - 1,
        2 * turn,
        1_000,
        6_000,
    ];
    let mut visits = Exhibition::new(11);
    for &ticks in lengths.iter().cycle().take(100) {
        let mut play = Play::begin(visits.admit(), Pace::CLOCK);
        for _ in 0..ticks {
            if done(&visits) {
                break;
            }
            play.tick(&mut visits);
        }
        if done(&visits) {
            break;
        }
    }
    assert_eq!(visits.current().expect("a match").number(), 1);
    assert_eq!(game(&visits), &reference);
}

#[test]
fn a_game_played_to_its_end_stops_play_and_the_next_visit_starts_a_new_match() {
    // White has a queen against a lone king.
    let mut exhibition = starting_from("8/8/8/4k3/8/8/8/KQ6 w - - 0 1", &[]);
    let white = exhibition.current().expect("a match").bird(Color::White);
    let mut play = Play::begin(exhibition.admit(), Pace::CLOCK);
    let mut acts = 0;
    // The rules end the game within 150 actions with no capture or pawn move.
    for _ in 0..200 * Pace::CLOCK.turn {
        if play.is_over() {
            break;
        }
        if let Some(Event::Act { transition, .. }) = play.tick(&mut exhibition) {
            acts += 1;
            assert_eq!(transition.outcome, game(&exhibition).outcome());
        }
    }
    assert!(play.is_over(), "the rules end every game");
    let outcome = game(&exhibition).outcome().expect("an ended game");
    eprintln!("queen against king: {outcome:?} after {acts} actions");
    assert_eq!(play.tick(&mut exhibition), None);

    let next = exhibition.admit();
    assert_eq!(next.number(), 2);
    assert_eq!(next.bird(Color::White), white.other());
    assert_eq!(next.game().position(), &Position::initial());
}

#[test]
fn a_fixture_starts_only_the_runs_first_match_partway_and_the_birds_play_on_from_there() {
    assert_eq!(Fixture::from_override(None), Fixture::None);
    assert_eq!(Fixture::from_override(Some("other")), Fixture::None);
    let fixtures = [
        ("middlegame", Fixture::Middlegame),
        ("mate", Fixture::Mate),
        ("dead-draw", Fixture::DeadDraw),
    ];
    let plain = Exhibition::new(5).admit().clone();
    assert_eq!(Exhibition::with_fixture(5, Fixture::None).admit(), &plain);
    for (name, fixture) in fixtures {
        assert_eq!(Fixture::from_override(Some(name)), fixture);
        let mut exhibition = Exhibition::with_fixture(5, fixture);
        let first = exhibition.admit().clone();
        // Only the game differs: the same bird plays White, and each bird
        // as strongly.
        assert_eq!(first.number(), 1, "{name}");
        assert_eq!(first.bird(Color::White), plain.bird(Color::White), "{name}");
        for bird in [Bird::Crow, Bird::Duck] {
            assert_eq!(first.strength(bird), plain.strength(bird), "{name}");
        }
        let position = first.game().position();
        let pieces = position.pieces().count();
        match fixture {
            Fixture::Middlegame => {
                assert_eq!((first.game().moves().len(), pieces), (17, 32));
                assert_eq!(position.side_to_move(), Color::Black);
            }
            Fixture::Mate => {
                assert_eq!((first.game().moves().len(), pieces), (3, 32));
                assert_eq!(position.side_to_move(), Color::Black);
            }
            Fixture::DeadDraw => {
                assert_eq!((first.game().moves().len(), pieces), (0, 4));
                assert!(position.is_check());
                assert_eq!(
                    position.legal_moves(),
                    [Move::parse("a1b2").unwrap()],
                    "the king can only take the bishop"
                );
            }
            Fixture::None => unreachable!(),
        }
        assert_eq!(first.game().outcome(), None, "{name}");

        // The birds play on from there. Mate and the dead draw end the game
        // with its first action.
        let mut play = Play::begin(exhibition.admit(), Pace::CLOCK);
        for _ in 0..2 * Pace::CLOCK.turn {
            if play.is_over() {
                break;
            }
            play.tick(&mut exhibition);
        }
        let played = game(&exhibition);
        let outcome = match fixture {
            Fixture::Middlegame => None,
            Fixture::Mate => Some(Outcome::Checkmate {
                winner: Color::Black,
            }),
            _ => Some(Outcome::Draw(DrawReason::DeadPosition)),
        };
        assert_eq!(played.outcome(), outcome, "{name}");
        let actions = match fixture {
            Fixture::Middlegame => 2,
            _ => 1,
        };
        assert_eq!(
            played.moves().len(),
            first.game().moves().len() + actions,
            "{name}"
        );

        // The next match starts from the standard position.
        if played.outcome().is_none() {
            resign(&mut exhibition);
        }
        let next = exhibition.admit();
        assert_eq!(next.number(), 2, "{name}");
        assert_eq!(next.game().position(), &Position::initial(), "{name}");
    }
}

#[test]
fn special_moves_claims_and_mates_stand_once_taken_and_are_never_taken_twice() {
    let knights_back_twice = ["g1f3", "g8f6", "f3g1", "f6g8"].repeat(2);
    let knights: Vec<&str> = knights_back_twice.to_vec();
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    let mv = |text| Action::Move(Move::parse(text).expect("a move"));
    let cases = [
        (
            "capture",
            "rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 2",
            &[][..],
            mv("e4d5"),
            None,
        ),
        (
            "castling",
            "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
            &[],
            mv("e1g1"),
            None,
        ),
        (
            "en passant",
            "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3",
            &[],
            mv("e5f6"),
            None,
        ),
        (
            // To a knight, which the search would not choose. The pawn on h2
            // keeps a knight and king against a king from ending the game.
            "promotion",
            "8/P6k/8/8/8/8/7P/K7 w - - 0 1",
            &[],
            mv("a7a8n"),
            None,
        ),
        (
            "checkmate",
            "6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1",
            &[],
            mv("a1a8"),
            Some(Outcome::Checkmate {
                winner: Color::White,
            }),
        ),
        (
            "draw claim",
            start,
            &knights[..],
            Action::ClaimDraw {
                claim: DrawClaim::Threefold,
                intended: None,
            },
            Some(Outcome::Draw(DrawReason::ThreefoldClaim)),
        ),
    ];
    let turn = Pace::CLOCK.turn;
    for (name, fen, moves, action, outcome) in cases {
        let mut exhibition = starting_from(fen, moves);
        let begun = game(&exhibition).clone();

        // A visit that ends just before the bird acts leaves the game as it
        // was.
        let mut play = Play::begin(exhibition.admit(), Pace::CLOCK);
        play.intend(&begun, action);
        play_for(&mut play, &mut exhibition, turn - 1);
        assert_eq!(play.reaching(), Some(action), "{name}");
        drop(play);
        assert_eq!(game(&exhibition), &begun, "{name}");

        // One that ends just after leaves the action taken, once.
        let mut play = Play::begin(exhibition.admit(), Pace::CLOCK);
        play.intend(&begun, action);
        let events = play_for(&mut play, &mut exhibition, turn);
        assert!(
            matches!(events.last(), Some((tick, Event::Act { action: taken, .. })) if *tick == turn && *taken == action),
            "{name}: {events:?}"
        );
        drop(play);
        let after = game(&exhibition).clone();
        assert_eq!(
            after.revision().actions,
            begun.revision().actions + 1,
            "{name}"
        );
        assert_eq!(after.outcome(), outcome, "{name}");
        if let Action::Move(mv) = action {
            assert_eq!(after.moves().last(), Some(&mv), "{name}");
            let played = begun.position().play(mv).expect("a legal move");
            assert_eq!(after.position(), &played, "{name}");
        }

        if outcome.is_none() {
            // The next visit goes on from there.
            let mut play = Play::begin(exhibition.admit(), Pace::CLOCK);
            play_for(&mut play, &mut exhibition, turn);
            let next = game(&exhibition);
            assert_eq!(
                next.revision().actions,
                after.revision().actions + 1,
                "{name}"
            );
            assert_eq!(
                &next.moves()[..after.moves().len()],
                after.moves(),
                "{name}"
            );
        } else {
            // An ended game has nothing more to play.
            let mut play = Play::begin(exhibition.current().expect("a match"), Pace::CLOCK);
            assert!(play.is_over(), "{name}");
            assert_eq!(play_for(&mut play, &mut exhibition, turn), [], "{name}");
            assert_eq!(game(&exhibition), &after, "{name}");
        }
    }
}

#[test]
fn a_search_unfinished_when_the_bird_must_reach_gives_the_best_action_it_had() {
    let pace = Pace {
        quota: 10,
        ..Pace::CLOCK
    };
    let mut exhibition = Exhibition::new(5);
    let current = playing_at(&mut exhibition, Strength::NORMAL).clone();
    let mut play = Play::begin(&current, pace);
    let events = play_for(&mut play, &mut exhibition, pace.turn);

    // By the reach, 120 quotas of 10 positions: an eighth of what Normal
    // looks at.
    let reached = pace.turn - pace.reach;
    let mut job = SearchJob::new(
        current.game(),
        current.search_settings(),
        current.search_seed(),
    )
    .expect("a search");
    job.run(reached * 10);
    assert!(!job.is_finished());
    let best = job.best_so_far().action;
    let actions: Vec<_> = events
        .iter()
        .map(|(tick, event)| match event {
            Event::Reach { action, .. } | Event::Act { action, .. } => (*tick, *action),
        })
        .collect();
    assert_eq!(actions, [(reached, best), (pace.turn, best)]);
}

#[test]
fn normal_play_has_its_action_within_three_ticks_and_the_strongest_within_26() {
    // The strongest bird's 100,000 positions fill 25 quotas, and the step
    // that concludes its search falls in a 26th. Each tick is played as on a
    // machine whose thread takes each quota within the frame it was set
    // going in.
    for (strength, ticks) in [(Strength::NORMAL, 3), (Strength { tenths: 20 }, 26)] {
        let mut exhibition = Exhibition::new(9);
        let mut play = Play::begin(playing_at(&mut exhibition, strength), Pace::CLOCK);
        for turn in 0..12 {
            let decided = (1..=ticks).find(|_| {
                if let Turn::Searching(search) = &mut play.turn {
                    search.wait();
                }
                play.tick(&mut exhibition);
                matches!(play.turn, Turn::Decided(_))
            });
            assert!(decided.is_some(), "{strength:?}, turn {turn}");
            play_for(
                &mut play,
                &mut exhibition,
                Pace::CLOCK.turn - decided.unwrap_or(0),
            );
            assert_eq!(game(&exhibition).moves().len(), turn + 1);
        }
    }
}

#[test]
fn the_birds_act_the_same_however_far_their_searches_fall_behind() {
    // Played as fast as the ticks can come, each search falls behind its
    // quotas until the bird must reach. Played as on a machine that keeps
    // up, each tick reads the report of the quota set going a tick before.
    let played = |keeping_up: bool| {
        let mut exhibition = Exhibition::new(9);
        let strongest = Strength { tenths: 20 };
        let mut play = Play::begin(playing_at(&mut exhibition, strongest), Pace::CLOCK);
        let mut events = Vec::new();
        for _ in 0..6 * Pace::CLOCK.turn {
            if keeping_up && let Turn::Searching(search) = &mut play.turn {
                search.wait();
            }
            if let Some(event) = play.tick(&mut exhibition) {
                events.push((play.ticks(), event));
            }
        }
        events
    };
    let events = played(false);
    assert_eq!(events.len(), 12);
    assert_eq!(events, played(true));
}

#[test]
fn each_match_draws_each_birds_strength_from_its_seed_around_normals() {
    // A match keeps its birds' strengths for every visit to it.
    let mut exhibition = Exhibition::new(21);
    let first = exhibition.admit().clone();
    let again = exhibition.admit().clone();
    for bird in [Bird::Crow, Bird::Duck] {
        assert_eq!(first.strength(bird), again.strength(bird));
    }
    assert_eq!(
        first.state().positions,
        ClockChessPositions {
            crow: first.strength(Bird::Crow).positions(),
            duck: first.strength(Bird::Duck).positions(),
        }
    );

    // Over many matches the tenths fall around Normal's, half a tenfold to
    // a standard deviation, within 1,000 and 100,000 positions, and the
    // crow's and the duck's differ.
    let mut tenths = Vec::new();
    let mut differ = 0;
    for seed in 0..4_000 {
        let mut exhibition = Exhibition::new(seed);
        let current = exhibition.admit();
        let [crow, duck] = [Bird::Crow, Bird::Duck].map(|bird| current.strength(bird));
        differ += usize::from(crow != duck);
        tenths.extend([crow.tenths, duck.tenths].map(f64::from));
    }
    let mean = tenths.iter().sum::<f64>() / tenths.len() as f64;
    let deviation =
        (tenths.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / tenths.len() as f64).sqrt();
    assert!((mean - 10.0).abs() < 0.1, "mean {mean}");
    assert!((4.6..=5.1).contains(&deviation), "deviation {deviation}");
    let at = |end: f64| tenths.iter().filter(|&&t| t == end).count() as f64 / tenths.len() as f64;
    for end in [0.0, 20.0] {
        assert!((0.01..=0.04).contains(&at(end)), "{end}: {}", at(end));
    }
    assert!(differ > 3_000, "{differ} of 4,000 matches");

    // Each tenth's positions and margin, from Normal's to either end.
    let strength = |tenths| Strength { tenths };
    assert_eq!(Strength::NORMAL.settings(), Level::Normal.settings());
    for (tenths, positions, margin) in [(0, 1_000, 40), (10, 10_000, 30), (20, 100_000, 20)] {
        assert_eq!(strength(tenths).positions(), positions);
        assert_eq!(strength(tenths).margin(), margin);
    }
}

#[test]
fn play_for_a_state_the_game_has_left_or_for_another_match_changes_nothing() {
    // Two plays at one match: the first to act moves the game on, and the
    // other's action, chosen for the state before, is refused.
    let turn = Pace::CLOCK.turn;
    let mut exhibition = Exhibition::new(13);
    let mut first = Play::begin(exhibition.admit(), Pace::CLOCK);
    let mut second = Play::begin(exhibition.admit(), Pace::CLOCK);
    let mut events = [Vec::new(), Vec::new()];
    for _ in 0..turn {
        events[0].extend(first.tick(&mut exhibition));
        events[1].extend(second.tick(&mut exhibition));
    }
    assert!(matches!(
        events[0][..],
        [Event::Reach { .. }, Event::Act { .. }]
    ));
    assert!(matches!(events[1][..], [Event::Reach { .. }]));
    assert_eq!(game(&exhibition).revision().actions, 1);
    assert!(second.is_over() && !first.is_over());

    // A play for a match that the run has left behind.
    resign(&mut exhibition);
    exhibition.admit();
    let next = exhibition.current().expect("a new match").clone();
    assert_eq!(play_for(&mut first, &mut exhibition, turn), []);
    assert!(first.is_over());
    assert_eq!(exhibition.current(), Some(&next));

    // A play for another run's match of the same number.
    let mut other = Exhibition::new(14);
    other.admit();
    let mut stray = Play::begin(Exhibition::new(13).admit(), Pace::CLOCK);
    assert_eq!(play_for(&mut stray, &mut other, turn), []);
    assert!(stray.is_over());
    assert_eq!(game(&other).revision().actions, 0);
}

fn clock(seed: u64) -> ClockState {
    let config = ClockConfig {
        event_profile: ClockEventProfile::Off,
        ..ClockConfig::default()
    };
    ClockScenario::init(config, seed)
}

/// The moves of the Clock's match in hand.
fn clock_moves(state: &ClockState) -> &[Move] {
    state.chess().current().expect("a match").game().moves()
}

/// Ticks `state` until the birds of its visit play, and returns how many
/// ticks that took: the visit's setup.
fn set_up(state: &mut ClockState) -> u64 {
    for ticks in 0..2_000 {
        let visit = state.chess_visit().expect("a visit");
        if visit.phase() == Phase::Playing {
            return ticks;
        }
        ClockScenario::step(state, &[], TICK);
    }
    panic!("the visit never set its board up");
}

#[test]
fn the_board_takes_only_ticks_that_move_and_pays_no_heed_to_the_time_of_day() {
    let mut quiet = clock(21);
    let mut busy = clock(21);
    assert_eq!(quiet.admit_chess_visit(), Ok(()));
    assert_eq!(busy.admit_chess_visit(), Ok(()));
    assert_eq!(
        busy.admit_chess_visit(),
        Err(Refusal::Busy),
        "one visit at a time"
    );

    let at = |hour, minute, second| ClockReading::new(hour, minute, second).expect("a time");
    let date = |day| ClockDate::new(2026, 11, day).expect("a date");
    // Steps that take no time play nothing, whatever the time does.
    for second in 0..120 {
        let reading = ClockAction::set_reading(at(9, 59, second % 60));
        ClockScenario::step(&mut busy, &[reading], Duration::ZERO);
    }
    let visit = busy.chess_visit().expect("a visit");
    assert_eq!((visit.phase(), visit.ticks()), (Phase::Arriving, 0));
    assert_eq!(visit.duck().ticks(), 0, "nor does the duck take a step");
    // Nor does any of the visit's time pass.
    let published = busy.chess_state().unwrap();
    assert_eq!(
        (published.elapsed_ticks, published.remaining_ticks),
        (0, VISIT_TICKS)
    );

    // The same visit in another Clock tells how long its setup takes.
    let setup = {
        let mut reference = clock(21);
        reference.admit_chess_visit().expect("a visit");
        set_up(&mut reference)
    };
    for tick in 1..=setup + 600 {
        let actions = match tick.checked_sub(setup) {
            Some(100) => vec![ClockAction::set_reading(at(10, 0, 0))],
            Some(200) => vec![ClockAction::set_reading(at(23, 59, 59).with_date(date(25)))],
            Some(201) => vec![ClockAction::set_reading(at(0, 0, 0).with_date(date(26)))],
            Some(400) => vec![ClockAction::set_reading(at(3, 15, 0))],
            _ => Vec::new(),
        };
        ClockScenario::step(&mut busy, &actions, TICK);
        ClockScenario::step(&mut quiet, &[], TICK);
        assert_eq!(
            busy.chess().current(),
            quiet.chess().current(),
            "tick {tick}"
        );
        let played = tick.saturating_sub(setup) / Pace::CLOCK.turn;
        assert_eq!(clock_moves(&busy).len() as u64, played, "tick {tick}");
        // Each tick that moves is one more of the visit's time.
        let published = busy.chess_state().unwrap();
        assert_eq!(published.elapsed_ticks, tick, "tick {tick}");
        assert_eq!(published.remaining_ticks, VISIT_TICKS - tick, "tick {tick}");
        assert_eq!(published.ending, None, "tick {tick}");
    }
}

#[test]
fn a_resize_ends_the_visit_and_the_match_goes_on_at_the_next_but_not_into_a_new_run() {
    let ticks = |state: &mut ClockState, count: u64| {
        for _ in 0..count {
            ClockScenario::step(state, &[], TICK);
        }
    };
    let turn = Pace::CLOCK.turn;
    let mut reference = clock(22);
    reference.admit_chess_visit().expect("a visit");
    let setup = set_up(&mut reference);
    ticks(&mut reference, 3 * turn);
    let moves = clock_moves(&reference).to_vec();
    assert_eq!(moves.len(), 3);

    let mut state = clock(22);
    state.admit_chess_visit().expect("a visit");
    ticks(&mut state, setup + 2 * turn);
    let aspect_ratio = state.aspect_ratio();
    state.set_aspect_ratio(aspect_ratio * 0.8);
    assert_ne!(state.aspect_ratio(), aspect_ratio);
    // A resize takes the board and the duck away at once, with their claim
    // on the arena, and the run says so.
    assert!(state.chess_visit().is_none(), "a resize ends the visit");
    assert!(state.chess_state().is_none());
    assert!(!state.arena.holds(crate::arena::Owner::Chess));
    let record = state.chess_run_state();
    assert_eq!(
        record.last_departure,
        Some(engine_common::ClockChessDeparture {
            visit_id: 1,
            tick: state.simulation_tick(),
            elapsed_ticks: setup + 2 * turn,
            ending: Ending::Resized,
            cut_short: Some(Ending::Resized),
        })
    );
    // The match keeps the two moves played, the last of them Black's.
    let left = record.current_match.expect("the match in hand");
    assert_eq!((left.number, left.actions, left.move_number), (1, 2, 2));
    assert_eq!(left.side_to_move, engine_common::ClockChessColor::White);
    assert_eq!(left.last_move, Some(moves[1].to_string()));
    assert_eq!(left.result, None);
    let board =
        engine_rapier::world::PhysicsId::new(crate::arena::ids::canonical::CHESS_BOARD.start);
    for entity in [board, duck::ENTITY] {
        assert!(
            state
                .arena
                .world()
                .is_none_or(|world| !world.contains_entity(entity))
        );
    }

    // Away from the board, nothing is played.
    ticks(&mut state, 1_000);
    assert_eq!(clock_moves(&state), &moves[..2]);

    // The next visit sets the board up in the new view, and plays on from
    // where the last left off.
    assert_eq!(state.admit_chess_visit(), Ok(()));
    set_up(&mut state);
    ticks(&mut state, turn);
    assert_eq!(state.chess().current().expect("a match").number(), 1);
    assert_eq!(clock_moves(&state), moves);

    assert!(state.pack_chess_visit(Ending::Next) && !state.pack_chess_visit(Ending::Next));
    assert!(
        clock(22).chess().current().is_none(),
        "a new run has no match"
    );
}

/// A Demo Clock with `events` switched on, which has heard the time.
fn demo(seed: u64, events: engine_common::ClockEvents) -> ClockState {
    let config = ClockConfig {
        event_profile: ClockEventProfile::Demo,
        events,
        ..ClockConfig::default()
    };
    let mut state = ClockScenario::init(config, seed);
    let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
    ClockScenario::step(&mut state, &[reading], Duration::ZERO);
    state
}

/// Ticks `state` `count` times.
fn run(state: &mut ClockState, count: u64) {
    for _ in 0..count {
        ClockScenario::step(state, &[], TICK);
    }
}

/// What `state` last told a person who asked for something.
fn told(state: &ClockState) -> Option<&'static str> {
    state.event_notice.map(|(notice, _)| notice)
}

/// Ticks `state` until the birds and their board have gone.
fn until_gone(state: &mut ClockState) {
    for _ in 0..VISIT_TICKS {
        if state.chess_visit().is_none() {
            return;
        }
        run(state, 1);
    }
    panic!("the visit never left");
}

/// Ticks a Demo `state` to its first event, which Chess must be.
fn until_the_schedule_brings_the_birds(state: &mut ClockState) {
    let deadline = state.next_event_tick().expect("a deadline");
    assert!((360..=600).contains(&deadline), "{deadline}");
    run(state, deadline - state.simulation_tick() - 1);
    assert!(state.chess_visit().is_none());
    run(state, 1);
    assert!(state.chess_visit().is_some(), "the schedule's visit");
}

#[test]
fn the_schedule_brings_the_birds_for_a_whole_visit_and_starts_nothing_else_until_they_have_gone() {
    use crate::events::EventLifecycle;
    use engine_common::ClockEventKind;
    // Demo waits six to ten seconds for its first event, and Chess is the
    // one it may pick. The visit holds the event slot.
    let mut state = demo(81, crate::digit_surface_tests::only(ClockEventKind::Chess));
    until_the_schedule_brings_the_birds(&mut state);
    let admitted = state.simulation_tick();
    assert_eq!(state.chess_visit().unwrap().phase(), Phase::Arriving);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Chess));
    assert_eq!(state.lifecycle(), EventLifecycle::Active);
    assert_eq!(state.event_id(), 1);
    assert_eq!(state.next_event_tick(), None);

    // With every event switched on, the schedule starts none while the
    // birds set up, play and pack up, and the time still changes on the
    // face, though no digit slides. Once it has, the visit skips whole
    // turns of its play, to three turns before it packs up, or its game
    // might end first.
    let mut settings = state.settings();
    settings.events = engine_common::ClockEvents::default();
    ClockScenario::step(
        &mut state,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    let (mut changed, mut skipped) = (false, 0);
    while let Some(ongoing) = state.chess_visit() {
        let age = ongoing.age();
        assert!(
            !ongoing.packing() || age >= visit::PACK_TICKS,
            "packed at {age}"
        );
        if age == 60 * u64::from(FIXED_HZ) {
            // The minute turns a second after the last reading, as it does
            // on the wall, which slides the digits of an idle Clock.
            for (minute, second) in [(8, 59), (9, 0)] {
                let reading = ClockReading::new(10, minute, second).unwrap();
                ClockScenario::step(&mut state, &[ClockAction::set_reading(reading)], TICK);
            }
            let digits = [Some(1), Some(0), Some(0), Some(9)];
            assert_eq!(state.display().digits, digits);
            changed = true;
            let turn = Pace::CLOCK.turn;
            let playing = state.chess_visit.as_mut().unwrap();
            let age = playing.age();
            skipped = (visit::PACK_TICKS - age) / turn * turn - 3 * turn;
            playing.skip_to(age + skipped);
        }
        assert_eq!(state.event_id(), 1, "at {age}");
        assert_eq!(state.event_kind(), Some(ClockEventKind::Chess), "at {age}");
        assert!(state.duck_visit.is_none() && state.crow_visit.is_none());
        assert!(state.spider_visit.is_none() && state.active_event.is_none());
        run(&mut state, 1);
        assert!(state.simulation_tick() - admitted + skipped <= VISIT_TICKS);
    }
    assert!(changed);
    let record = state.chess_run_state();
    assert_eq!(record.visits, 1);
    let departure = record.last_departure.unwrap();
    assert_eq!(departure.visit_id, 1);
    // The visit took its first step in the tick the schedule brought it.
    let lasted = state.simulation_tick() - admitted + 1 + skipped;
    assert_eq!(departure.elapsed_ticks, lasted);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::TimeUp, None)
    );

    // The slot cools down as after any event, and the schedule picks the
    // next from the others.
    assert_eq!(state.lifecycle(), EventLifecycle::Cooldown);
    let left = state.simulation_tick();
    while state.event_id() == 1 {
        run(&mut state, 1);
        assert!(state.simulation_tick() - left <= 12 * 60, "no next event");
    }
    assert_ne!(state.last_started_event, Some(ClockEventKind::Chess));
}

#[test]
fn next_sends_the_birds_home_and_starts_nothing_until_they_have_gone() {
    use engine_common::ClockEventKind;
    let mut state = clock(82);
    let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
    let next = ClockAction::next_event();
    ClockScenario::step(&mut state, &[reading], Duration::ZERO);
    let preview = ClockAction::preview_event(ClockEventKind::Chess);
    ClockScenario::step(&mut state, &[preview], Duration::ZERO);
    set_up(&mut state);
    let id = state.event_id();
    // Next has the birds pack up, and a second Next while they do starts
    // nothing.
    for _ in 0..2 {
        ClockScenario::step(&mut state, std::slice::from_ref(&next), Duration::ZERO);
        assert!(state.chess_visit().unwrap().packing());
        assert_eq!(state.chess_visit().unwrap().ending(), Some(Ending::Next));
        assert_eq!(
            told(&state),
            Some("The birds are packing up their chess board")
        );
        assert_eq!(state.event_id(), id);
        assert_eq!(state.event_kind(), Some(ClockEventKind::Chess));
        run(&mut state, 60);
    }
    until_gone(&mut state);
    let departure = state.chess_run_state().last_departure.unwrap();
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, None)
    );
    // Once they have gone, Next goes on from Chess to Snow.
    ClockScenario::step(&mut state, &[next], Duration::ZERO);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Snow));
}

#[test]
fn switching_chess_off_sends_the_birds_home_but_turning_the_schedule_off_lets_them_play_on() {
    use engine_common::{ClockEventKind, ClockTimeFormat};
    let mut state = demo(83, crate::digit_surface_tests::only(ClockEventKind::Chess));
    until_the_schedule_brings_the_birds(&mut state);
    let configure = |state: &mut ClockState, settings| {
        let action = ClockAction::configure(settings);
        ClockScenario::step(state, &[action], Duration::ZERO);
    };
    // Off brings no more visits, and lets the one under way play on.
    let mut settings = state.settings();
    settings.event_profile = ClockEventProfile::Off;
    configure(&mut state, settings);
    assert_eq!(state.next_event_tick(), None);
    set_up(&mut state);
    run(&mut state, 3 * Pace::CLOCK.turn);
    assert!(!state.chess_visit().unwrap().packing());

    // Switched off, Chess sends the birds home.
    settings.events.chess = false;
    configure(&mut state, settings);
    assert!(state.chess_visit().unwrap().packing());
    until_gone(&mut state);
    let departure = state.chess_run_state().last_departure.unwrap();
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::SwitchedOff, None)
    );

    // A visit previewed with Chess switched off stays through every other
    // change.
    let preview = ClockAction::preview_event(ClockEventKind::Chess);
    ClockScenario::step(&mut state, &[preview], Duration::ZERO);
    assert!(
        state.chess_visit().is_some(),
        "a preview of a switched-off event"
    );
    settings.time_format = ClockTimeFormat::TwelveHour;
    configure(&mut state, settings);
    settings.event_profile = ClockEventProfile::Calm;
    configure(&mut state, settings);
    assert!(!state.chess_visit().unwrap().packing());
}

#[test]
fn the_birds_close_an_open_ceiling_so_that_nothing_comes_down_on_the_board() {
    use crate::ceiling::Phase as Ceiling;
    use engine_common::ClockEventKind;
    let mut state = clock(84);
    let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
    ClockScenario::step(&mut state, &[reading], Duration::ZERO);
    assert!(state.ceiling.start(7));
    run(&mut state, 120);
    assert_ne!(state.ceiling.phase, Ceiling::Closed);
    // Turned away, the birds leave it as it is.
    let preview = ClockAction::preview_event(ClockEventKind::ColorCycle);
    ClockScenario::step(&mut state, &[preview], Duration::ZERO);
    assert_eq!(state.admit_chess_visit(), Err(Refusal::Event));
    assert_ne!(state.ceiling.phase, Ceiling::Closed);
    state.finish_event();
    let cancellations = state.ceiling.cancellations;
    state.admit_chess_visit().expect("a visit");
    assert_eq!(state.ceiling.phase, Ceiling::Closed);
    assert_eq!(state.ceiling.cancellations, cancellations + 1);
}

#[test]
fn encode_and_decode_action_round_trip_every_variant() {
    use engine_chess::DrawClaim;
    let cases = [
        Action::Move(Move::parse("e2e4").unwrap()),
        Action::Move(Move::parse("e7e8q").unwrap()),
        Action::ClaimDraw {
            claim: DrawClaim::Threefold,
            intended: None,
        },
        Action::ClaimDraw {
            claim: DrawClaim::Threefold,
            intended: Some(Move::parse("g1f3").unwrap()),
        },
        Action::ClaimDraw {
            claim: DrawClaim::FiftyMoves,
            intended: None,
        },
        Action::ClaimDraw {
            claim: DrawClaim::FiftyMoves,
            intended: Some(Move::parse("d7d8n").unwrap()),
        },
        Action::Resign,
    ];
    for action in cases {
        let encoded = encode_action(action);
        assert!(
            !encoded.is_empty()
                && encoded.len() <= 24
                && encoded
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b':'),
            "encoded action must fit station packet rules: {encoded:?}"
        );
        assert_eq!(decode_action(&encoded), Some(action), "{encoded:?}");
    }
    for bad in ["", "e2e4 ", "claim:bad", "claim:fifty:zzzz", "resign:now"] {
        assert_eq!(decode_action(bad), None, "{bad:?}");
    }
}

#[test]
fn two_clocks_play_alternating_moves_and_stay_in_sync_across_pack_and_restart() {
    use crate::{ClockChessNetEvent, RemoteChessVisit};

    let mut duck_clock = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 800.0 / 480.0,
            event_profile: ClockEventProfile::Off,
            ..ClockConfig::default()
        },
        101,
    );
    let mut crow_clock = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 1024.0 / 768.0,
            event_profile: ClockEventProfile::Off,
            ..ClockConfig::default()
        },
        202,
    );
    let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
    ClockScenario::step(
        &mut duck_clock,
        std::slice::from_ref(&reading),
        Duration::ZERO,
    );
    ClockScenario::step(
        &mut crow_clock,
        std::slice::from_ref(&reading),
        Duration::ZERO,
    );

    let (match_id, _) = duck_clock.chess().next_remote_proposal(1);
    assert!(duck_clock.admit_remote_chess_visit(RemoteChessVisit {
        match_id,
        duck_white: true,
        expected_actions: 0,
        local_bird: Bird::Duck,
        peer: "Cabinet".into(),
        peer_scarf: 2,
        require_enabled: false,
    }));
    assert!(crow_clock.admit_remote_chess_visit(RemoteChessVisit {
        match_id,
        duck_white: true,
        expected_actions: 0,
        local_bird: Bird::Crow,
        peer: "Clock".into(),
        peer_scarf: 5,
        require_enabled: true,
    }));

    let mut duck_sent = 0usize;
    let mut crow_sent = 0usize;
    let dt = Duration::from_secs_f64(1.0 / FIXED_HZ as f64);
    for _ in 0..(45 * FIXED_HZ as usize) {
        ClockScenario::step(&mut duck_clock, &[], dt);
        ClockScenario::step(&mut crow_clock, &[], dt);

        for ev in duck_clock.take_chess_net_events() {
            if let ClockChessNetEvent::LocalMove {
                match_id: id,
                actions,
                action,
                ..
            } = ev
            {
                duck_sent += 1;
                assert!(crow_clock.deliver_remote_chess_move(id, actions, &action));
            }
        }
        for ev in crow_clock.take_chess_net_events() {
            if let ClockChessNetEvent::LocalMove {
                match_id: id,
                actions,
                action,
                ..
            } = ev
            {
                crow_sent += 1;
                assert!(duck_clock.deliver_remote_chess_move(id, actions, &action));
            }
        }

        let duck_actions = duck_clock
            .chess()
            .current()
            .map_or(0, |m| m.game().revision().actions);
        let crow_actions = crow_clock
            .chess()
            .current()
            .map_or(0, |m| m.game().revision().actions);
        if duck_actions >= 4 && crow_actions >= 4 {
            break;
        }
    }

    assert!(duck_sent >= 2, "duck should have computed at least 2 moves");
    assert!(crow_sent >= 2, "crow should have computed at least 2 moves");
    let duck_game = duck_clock.chess().current().unwrap().game();
    let crow_game = crow_clock.chess().current().unwrap().game();
    assert_eq!(duck_game.revision().actions, crow_game.revision().actions);
    assert!(duck_game.revision().actions >= 4);
    assert_eq!(duck_game.moves(), crow_game.moves());
    assert_eq!(duck_game.position(), crow_game.position());

    // Packing up on one Clock emits Pack once and packs up the peer without echoing back.
    let saved_actions = duck_game.revision().actions;
    assert!(duck_clock.pack_chess_visit(Ending::Next));
    let events = duck_clock.take_chess_net_events();
    assert!(events.iter().any(|ev| matches!(
        ev,
        ClockChessNetEvent::Pack { peer, match_id: id } if peer == "Cabinet" && *id == match_id
    )));
    assert!(crow_clock.pack_remote_chess(match_id));
    assert!(
        crow_clock.take_chess_net_events().is_empty(),
        "peer pack must not echo ChessPack back"
    );
    until_gone(&mut duck_clock);
    until_gone(&mut crow_clock);

    // Resuming the same unfinished match succeeds on both Clocks with matching actions.
    assert!(duck_clock.admit_remote_chess_visit(RemoteChessVisit {
        match_id,
        duck_white: true,
        expected_actions: saved_actions,
        local_bird: Bird::Duck,
        peer: "Cabinet".into(),
        peer_scarf: 2,
        require_enabled: false,
    }));
    assert!(crow_clock.admit_remote_chess_visit(RemoteChessVisit {
        match_id,
        duck_white: true,
        expected_actions: saved_actions,
        local_bird: Bird::Crow,
        peer: "Clock".into(),
        peer_scarf: 5,
        require_enabled: true,
    }));
    assert_eq!(
        crow_clock
            .chess()
            .current()
            .unwrap()
            .game()
            .revision()
            .actions,
        saved_actions
    );

    // A restarted peer has no matching unfinished game and refuses stale resume cleanly.
    let mut restarted = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 1024.0 / 768.0,
            event_profile: ClockEventProfile::Off,
            ..ClockConfig::default()
        },
        303,
    );
    ClockScenario::step(&mut restarted, &[reading], Duration::ZERO);
    assert!(!restarted.admit_remote_chess_visit(RemoteChessVisit {
        match_id,
        duck_white: true,
        expected_actions: saved_actions,
        local_bird: Bird::Crow,
        peer: "Clock".into(),
        peer_scarf: 5,
        require_enabled: true,
    }));
    assert!(restarted.chess_visit().is_none());
    // Starting fresh (`expected_actions == 0`) succeeds cleanly after refusal.
    assert!(restarted.admit_remote_chess_visit(RemoteChessVisit {
        match_id: match_id + 1,
        duck_white: false,
        expected_actions: 0,
        local_bird: Bird::Crow,
        peer: "Clock".into(),
        peer_scarf: 5,
        require_enabled: true,
    }));
}

#[test]
fn illegal_remote_chess_move_stops_play_and_packs_up_without_mutating_board() {
    use crate::{ClockChessNetEvent, RemoteChessVisit};

    let mut crow_clock = clock(311);
    let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
    ClockScenario::step(&mut crow_clock, &[reading], Duration::ZERO);
    let match_id = 777;
    assert!(crow_clock.admit_remote_chess_visit(RemoteChessVisit {
        match_id,
        duck_white: true,
        expected_actions: 0,
        local_bird: Bird::Crow,
        peer: "Clock".into(),
        peer_scarf: 1,
        require_enabled: true,
    }));
    // Malformed strings are ignored cleanly.
    assert!(!crow_clock.deliver_remote_chess_move(match_id, 0, "not-a-move"));
    // Wrong match ID is ignored cleanly.
    assert!(!crow_clock.deliver_remote_chess_move(match_id + 1, 0, "e2e4"));
    // Syntactically valid but illegal move from initial position stops play cleanly.
    assert!(crow_clock.deliver_remote_chess_move(match_id, 0, "a1a8"));
    set_up(&mut crow_clock);
    run(&mut crow_clock, 5);
    let visit = crow_clock.chess_visit().expect("visit packs up cleanly");
    assert!(visit.packing());
    assert_eq!(visit.ending(), Some(Ending::PlayStopped));
    assert_eq!(
        crow_clock
            .chess()
            .current()
            .unwrap()
            .game()
            .revision()
            .actions,
        0
    );
    assert!(crow_clock.take_chess_net_events().iter().any(|ev| matches!(
        ev,
        ClockChessNetEvent::Pack { match_id: id, .. } if *id == match_id
    )));
}
