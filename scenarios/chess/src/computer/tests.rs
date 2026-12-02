//! The computer's turns, tick by tick. The tests' ticks wait for the
//! computer's search, so that the computer moves at the same tick on any
//! machine, except where a test says otherwise.

use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use engine_chess::search::{Decision, SearchJob};
use engine_chess::{Action as GameAction, Color, Game, Outcome, Position};

use super::{MOVE_INTERVAL, SEARCH_QUOTA, search_seed};
use crate::controls::{Modal, Notice};
use crate::layout::{ActionKind, DialogButton};
use crate::tests::{
    SEED, START, TICK, game, mv, press, square, table, tap_action, tap_dialog, tap_square, ticks,
    ticks_to_act, wait,
};
use crate::*;

/// White mates at once with Rd8.
const MATE_IN_ONE: &str = "6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1";

/// White at Easy against Black at Normal.
const COMPUTERS: Players = Players {
    white: Player::Computer(Level::Easy),
    black: Player::Computer(Level::Normal),
};

/// A person plays White, and the computer plays Black at `level`.
fn against(level: Level) -> Players {
    Players {
        white: Player::Human,
        black: Player::Computer(level),
    }
}

/// What the search at `level` chooses in `game`, a game of the tables'
/// seed, searched here to its end.
fn chosen(game: &Game, level: Level) -> Decision {
    chosen_with(game, level, SEED)
}

/// What the search at `level` chooses in `game`, a game of `seed`, searched
/// here to its end.
fn chosen_with(game: &Game, level: Level, seed: u64) -> Decision {
    let seed = search_seed(seed, game.revision().actions);
    let mut job = SearchJob::new(game, level.settings(), seed).unwrap();
    job.run(u64::MAX);
    *job.decision().unwrap()
}

/// `game` after the action that the search at `level` chooses in it.
fn answered(game: &Game, level: Level) -> Game {
    answered_with(game, level, SEED)
}

/// `game`, a game of `seed`, after the action that the search at `level`
/// chooses in it.
fn answered_with(game: &Game, level: Level, seed: u64) -> Game {
    let decision = chosen_with(game, level, seed);
    let mut game = game.clone();
    let mover = game.position().side_to_move();
    game.apply(decision.revision, mover, decision.action)
        .unwrap();
    game
}

/// `game` after each side plays what its search chooses, `actions` times.
fn played(game: &Game, players: Players, actions: usize) -> Game {
    (0..actions).fold(game.clone(), |game, _| {
        match players.of(game.position().side_to_move()) {
            Player::Computer(level) => answered(&game, level),
            Player::Human => panic!("a person is to move"),
        }
    })
}

#[test]
fn the_computer_plays_what_its_search_chose_once_the_interval_has_passed() {
    for level in [Level::Easy, Level::Normal] {
        // The turn begins with the tick as the table is laid.
        let state = &mut table(START, "e2e4", against(level), View::default());
        let before = state.game().clone();
        // Their searches choose within the first quota, and the action then
        // waits for the interval.
        assert_eq!(state.search(), Some(Search::Chosen), "{level:?}");
        wait(state, ticks(MOVE_INTERVAL) - 2);
        assert_eq!(state.game(), &before, "{level:?} waits out the interval");
        wait(state, 1);
        assert_eq!(state.game(), &answered(&before, level), "{level:?}");
        // The move crosses the board like any other, and then the person is
        // to move.
        assert_eq!(
            state.presentation().transition.map(|moving| moving.mv),
            state.game().moves().last().copied(),
        );
        assert_eq!(state.settle(), None);
        assert_eq!(state.search(), None);
        tap_square(state, square("d2"));
        assert_eq!(state.controls().selection(), Some(square("d2")));
    }
}

#[test]
fn hard_looks_at_a_quota_of_positions_a_tick_and_waits_for_the_next() {
    let state = &mut table(START, "e2e4", against(Level::Hard), View::default());
    let before = state.game().clone();
    // The turn began with a quota under way, and its first tick set another
    // going. Until the next tick, the search takes no more.
    assert_eq!(state.settle(), Some(2 * SEARCH_QUOTA));
    assert_eq!(state.search(), Some(Search::Thinking));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(state.settle(), Some(2 * SEARCH_QUOTA));
    wait(state, 1);
    assert_eq!(state.settle(), Some(3 * SEARCH_QUOTA));

    let taken = 2 + ticks_to_act(state);
    let decision = chosen(&before, Level::Hard);
    assert_eq!(state.game(), &answered(&before, Level::Hard));
    // The move comes at the first tick at which the search has had quotas
    // enough for every position it looked at, and that is after the
    // interval.
    let quotas = decision.nodes.div_ceil(SEARCH_QUOTA);
    assert!(
        (quotas..=quotas + 1).contains(&(taken as u64)),
        "{taken} ticks for {} positions",
        decision.nodes
    );
    assert!(taken > ticks(MOVE_INTERVAL));
}

#[test]
fn two_computers_take_turns_an_interval_apart_until_the_game_ends() {
    let state = &mut table(START, "", COMPUTERS, View::default());
    let start = state.game().clone();
    // The table's tick was the first of White's turn.
    assert_eq!(ticks_to_act(state), ticks(MOVE_INTERVAL) - 1);
    for _ in 0..3 {
        assert_eq!(ticks_to_act(state), ticks(MOVE_INTERVAL));
    }
    assert_eq!(state.game(), &played(&start, COMPUTERS, 4));
    // Nobody at the board may move a piece or resign for the computer.
    press(state, Button::Confirm);
    assert_eq!(state.controls().notice(), Some(Notice::ComputerToMove));
    assert_eq!(state.controls().offers(), controls::Offers::default());

    // The game stays as it ended while its result shows.
    let state = &mut table(MATE_IN_ONE, "", COMPUTERS, View::default());
    ticks_to_act(state);
    assert_eq!(state.game().moves(), &[mv("d1d8")]);
    assert_eq!(
        state.game().outcome(),
        Some(Outcome::Checkmate {
            winner: Color::White
        })
    );
    let ended = state.game().clone();
    wait(state, 2 * ticks(MOVE_INTERVAL));
    assert_eq!(state.game(), &ended);
    assert_eq!(state.settle(), None);
}

#[test]
fn two_computers_show_their_result_for_a_while_and_then_play_again() {
    let state = &mut table(MATE_IN_ONE, "", COMPUTERS, View::default());
    ticks_to_act(state);
    let ended = state.game().clone();
    let seed = state.seed();
    // The result stays for its time, and then the two play again.
    assert_eq!(state.next_game_in(), Some(RESULT_HOLD));
    wait(state, ticks(RESULT_HOLD) - 1);
    assert_eq!(state.game(), &ended);
    assert!(state.next_game_in().unwrap() < TICK);
    wait(state, 1);
    // The next game starts from the standard position, with the same
    // levels and a number and a seed of its own, and they play it with its
    // seed.
    let next = state.game().clone();
    assert_eq!(
        next,
        Game::new(next.revision().session, Position::initial())
    );
    assert_ne!(next.revision().session, ended.revision().session);
    assert_ne!(state.seed(), seed);
    assert_eq!(state.players(), COMPUTERS);
    assert_eq!(state.next_game_in(), None);
    assert_eq!(ticks_to_act(state), ticks(MOVE_INTERVAL));
    let first = answered_with(&next, Level::Easy, state.seed());
    assert_eq!(state.game(), &first);

    // A game put on the board shows its result for the whole time, however
    // long the game before showed its own.
    let state = &mut table(MATE_IN_ONE, "", COMPUTERS, View::default());
    ticks_to_act(state);
    let ended = state.game().clone();
    wait(state, ticks(RESULT_HOLD) / 2);
    state.start(ended.clone(), COMPUTERS, SEED);
    assert_eq!(state.next_game_in(), Some(RESULT_HOLD));
    // The people watching cannot move a piece meanwhile, and the menu stops
    // the time. A new game takes only buttons pressed after it began.
    wait(state, 1);
    press(state, Button::Confirm);
    assert_eq!(state.controls().notice(), Some(Notice::GameOver));
    tap_action(state, ActionKind::Menu);
    let left = state.next_game_in().unwrap();
    wait(state, 2 * ticks(RESULT_HOLD));
    assert_eq!(state.next_game_in(), Some(left));
    assert_eq!(state.game(), &ended);
    press(state, Button::Back);
    assert!(!state.menu().is_open());
    wait(state, ticks(left));
    assert!(state.game().moves().is_empty());

    // Steps that add up to the time exactly end it.
    let state = &mut table(MATE_IN_ONE, "", COMPUTERS, View::default());
    ticks_to_act(state);
    let second = |state: &mut ChessState| {
        let nothing = ChessAction::Hold(Buttons::NONE).encode();
        ChessScenario::step(state, &[nothing], Duration::from_secs(1));
    };
    for _ in 0..RESULT_HOLD.as_secs() - 1 {
        second(state);
    }
    assert!(state.game().outcome().is_some());
    second(state);
    assert!(state.game().moves().is_empty());

    // A game with a person in it stays as it ended.
    let finished = "f2f3 e7e5 g2g4 d8h4";
    let state = &mut table(START, finished, against(Level::Normal), View::default());
    wait(state, 2 * ticks(RESULT_HOLD));
    assert_eq!(state.game(), &game(START, finished));
    assert_eq!(state.next_game_in(), None);
}

#[test]
fn a_turn_the_game_leaves_behind_ends_without_playing() {
    // The person resigns while Hard is still searching.
    let state = &mut table(START, "e2e4", against(Level::Hard), View::default());
    tap_action(state, ActionKind::Resign);
    tap_dialog(state, DialogButton::Resign);
    assert_eq!(
        state.game().outcome(),
        Some(Outcome::Resignation {
            winner: Color::Black
        })
    );
    assert_eq!(state.settle(), None, "the search has ended");
    let resigned = state.game().clone();
    wait(state, 2 * ticks(MOVE_INTERVAL));
    assert_eq!(state.game(), &resigned);

    // A host plays for the computer while it searches. The person is then
    // to move, and the computer's next turn is its own.
    let state = &mut table(START, "e2e4", against(Level::Normal), View::default());
    let revision = state.game().revision();
    state
        .play(revision, Color::Black, GameAction::Move(mv("c7c5")))
        .unwrap();
    assert_eq!(state.settle(), None);
    wait(state, 2 * ticks(MOVE_INTERVAL));
    assert_eq!(state.game(), &game(START, "e2e4 c7c5"));

    // A new game takes the board while Hard is still searching. It has the
    // old game's number and as many actions, so the old search's move would
    // name its revision, but the new game gets a turn of its own.
    let state = &mut table(START, "e2e4", against(Level::Hard), View::default());
    wait(state, 1);
    let replacement = game(START, "d2d4");
    assert_eq!(replacement.revision(), state.game().revision());
    state.start(replacement.clone(), against(Level::Normal), SEED);
    assert_eq!(ticks_to_act(state), ticks(MOVE_INTERVAL));
    assert_eq!(state.game(), &answered(&replacement, Level::Normal));
}

#[test]
fn the_dialog_that_asks_before_resigning_stays_open_while_the_computer_moves() {
    let state = &mut table(START, "e2e4", against(Level::Normal), View::default());
    let before = state.game().clone();
    tap_action(state, ActionKind::Resign);
    ticks_to_act(state);
    assert_eq!(state.game(), &answered(&before, Level::Normal));
    assert!(matches!(
        state.controls().modal(),
        Some(Modal::Resign {
            player: Color::White,
            ..
        })
    ));
    tap_dialog(state, DialogButton::Resign);
    assert_eq!(
        state.game().outcome(),
        Some(Outcome::Resignation {
            winner: Color::Black
        })
    );
}

#[test]
fn the_computer_plays_the_same_moves_when_nothing_waits_for_its_search() {
    // The ticks come as fast as the test sends them, without waiting for
    // the search, as the client's do. The computer plays as soon as its
    // search has finished and the interval has passed.
    let state = &mut table(START, "", COMPUTERS, View::default());
    let start = state.game().clone();
    let deadline = Instant::now() + Duration::from_secs(60);
    while state.game().revision().actions < 4 {
        assert!(Instant::now() < deadline, "the computer stopped playing");
        let nothing = ChessAction::Hold(Buttons::NONE).encode();
        ChessScenario::step(state, &[nothing], TICK);
        thread::sleep(Duration::from_micros(100));
    }
    assert_eq!(state.game(), &played(&start, COMPUTERS, 4));
}

#[test]
fn a_game_put_back_with_its_seed_is_played_the_same_way_under_any_number() {
    // Two computers play the game's first six moves.
    let six_moves = |state: &mut ChessState| {
        while state.game().revision().actions < 6 {
            ticks_to_act(state);
        }
        state.game().moves().to_vec()
    };
    // A game numbered `session` put on the board with `seed`.
    let put_back = |session: u64, seed: u64| {
        let state = &mut ChessState::new(ChessConfig::default(), session);
        state.start(Game::new(session, Position::initial()), COMPUTERS, seed);
        six_moves(state)
    };
    let moves = put_back(1, SEED);
    assert_eq!(
        put_back(2, SEED),
        moves,
        "the number does not vary the play"
    );
    assert_ne!(put_back(1, SEED + 1), moves, "the seed does");
    // A game that the scenario starts is seeded by its number.
    let config = ChessConfig {
        players: COMPUTERS,
        ..ChessConfig::default()
    };
    assert_eq!(six_moves(&mut ChessScenario::init(config, SEED)), moves);
}

#[test]
fn each_action_of_each_game_has_a_seed_of_its_own() {
    let seeds: HashSet<u64> = (1..=3)
        .flat_map(|seed| (0..200).map(move |actions| search_seed(seed, actions)))
        .collect();
    assert_eq!(seeds.len(), 3 * 200);
}
